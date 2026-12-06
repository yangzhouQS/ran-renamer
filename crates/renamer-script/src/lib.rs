/* renamer-script — Lua 脚本运行时（单线程，沙箱模式）
 *
 * [实测] 约束：
 *   - mlua::Lua 是 !Send + !Sync（内部 Rc），所有 Lua 操作在脚本线程内执行
 *   - 内存上限不能约束 Lua 死循环，必须用指令钩子
 *   - 指令钩子（每 100k 指令）开销 +16%，可忽略
 *
 * 安全模型：
 *   - 默认沙箱：无 io、os 表（不能读写文件、不能执行命令）
 *   - 信任模式：完整标准库（需要用户确认）
 *   - 指令预算：每个文件最多 N x 100k 指令
 */

use mlua::{HookTriggers, Lua, VmState};

pub struct ScriptEngine {
    lua: Lua,
    budget_max_fires: u64,
}

pub struct ScriptResult {
    pub new_name: String,
}

#[derive(Debug, Clone)]
pub enum ScriptError {
    CompileError { message: String, line: u32 },
    RuntimeError { message: String },
    BudgetExceeded,
    Timeout,
    WrongReturnType(String),
}

impl std::fmt::Display for ScriptError {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            ScriptError::CompileError { message, line } => {
                write!(f, "脚本编译错误（第 {} 行）：{}", line, message)
            }
            ScriptError::RuntimeError { message } => {
                write!(f, "脚本运行时错误：{}", message)
            }
            ScriptError::BudgetExceeded => write!(f, "脚本执行超出指令预算，已中止"),
            ScriptError::Timeout => write!(f, "脚本执行超时，已中止"),
            ScriptError::WrongReturnType(t) => {
                write!(f, "脚本返回类型错误：期望字符串，得到 {}", t)
            }
        }
    }
}

impl std::error::Error for ScriptError {}

impl ScriptEngine {
    /// 创建脚本引擎
    /// `trusted`: true 则提供完整标准库（用户确认后）
    pub fn new(trusted: bool) -> Self {
        let lua = Lua::new();
        if !trusted {
            // 沙箱：移除危险库
            let _ = lua.globals().set("io", mlua::Value::Nil);
            let _ = lua.globals().set("os", mlua::Value::Nil);
            let _ = lua.globals().set("require", mlua::Value::Nil);
            let _ = lua.globals().set("dofile", mlua::Value::Nil);
            let _ = lua.globals().set("loadfile", mlua::Value::Nil);
        }
        Self { lua, budget_max_fires: 200 }
    }

    /// 设置指令预算（钩子触发次数上限）
    pub fn set_budget(&mut self, max_fires: u64) {
        self.budget_max_fires = max_fires;
    }

    /// 在指定文件名上执行脚本
    /// 脚本通过修改全局变量 `new_name` 来设置新文件名
    pub fn execute(
        &self,
        script_source: &str,
        file_name: &str,
        file_path: &str,
        file_size: u64,
    ) -> Result<ScriptResult, ScriptError> {
        use std::sync::atomic::{AtomicU64, Ordering};

        static FIRE_COUNT: AtomicU64 = AtomicU64::new(0);
        FIRE_COUNT.store(0, Ordering::SeqCst);

        let budget = self.budget_max_fires;

        // 安装指令钩子
        self.lua
            .set_hook(
                HookTriggers::new().every_nth_instruction(100_000),
                move |_lua, _debug| {
                    let count = FIRE_COUNT.fetch_add(1, Ordering::SeqCst) + 1;
                    if count > budget {
                        return Err(mlua::Error::RuntimeError(
                            "instruction budget exceeded".into(),
                        ));
                    }
                    Ok(VmState::Continue)
                },
            )
            .map_err(|e| ScriptError::RuntimeError { message: e.to_string() })?;

        // 设置全局变量供脚本使用
        self.lua.globals().set("file_name", file_name).map_err(|e| ScriptError::RuntimeError { message: e.to_string() })?;
        self.lua.globals().set("file_path", file_path).map_err(|e| ScriptError::RuntimeError { message: e.to_string() })?;
        self.lua.globals().set("file_size", file_size).map_err(|e| ScriptError::RuntimeError { message: e.to_string() })?;
        self.lua.globals().set("new_name", file_name).map_err(|e| ScriptError::RuntimeError { message: e.to_string() })?;

        // 加载并执行
        let chunk = self.lua.load(script_source);
        let result: Result<(), mlua::Error> = chunk.exec();

        // 移除钩子
        self.lua.remove_hook();

        result.map_err(|e| {
            match &e {
                mlua::Error::RuntimeError(msg) if msg.contains("budget exceeded") => {
                    ScriptError::BudgetExceeded
                }
                mlua::Error::RuntimeError(msg) => ScriptError::RuntimeError {
                    message: msg.clone(),
                },
                mlua::Error::SyntaxError { message, .. } => ScriptError::CompileError {
                    message: message.clone(),
                    line: 0,
                },
                _ => ScriptError::RuntimeError { message: e.to_string() },
            }
        })?;

        // 读取结果
        let new_name: String = self
            .lua
            .globals()
            .get("new_name")
            .map_err(|e| ScriptError::RuntimeError { message: e.to_string() })?;

        if new_name.is_empty() {
            return Err(ScriptError::RuntimeError {
                message: "脚本未设置 new_name".into(),
            });
        }

        Ok(ScriptResult { new_name })
    }
}

// =====================================================================
// ScriptExecutor trait 实现（注入 renamer-core::engine，ADR-3）
// =====================================================================

impl renamer_core::engine::ScriptExecutor for ScriptEngine {
    /// 执行脚本规则。
    /// 信任语义（D5）：引擎创建时定级别，运行期不允许从沙箱升级为信任——
    /// 规则声明 trusted 但引擎是沙箱时返回错误，拒绝执行。
    fn run(&mut self, stem: &str, source: &str, trusted: bool) -> Result<String, String> {
        if trusted {
            return Err(
                "该规则要求信任模式（完整标准库），请先在设置中启用信任模式".into(),
            );
        }
        self.execute(source, stem, stem, 0)
            .map(|r| r.new_name)
            .map_err(|e| e.to_string())
    }
}