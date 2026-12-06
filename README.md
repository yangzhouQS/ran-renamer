# ReNamer — 批量重命名工具

Windows 桌面批量重命名工具（Rust + egui）。GUI 与 CLI 双形态，17 种重命名规则、
元标签替换、Lua 脚本规则、正则（ReDoS 防护）、嵌套目录由内向外处理、完整撤销日志。

**当前版本：v0.3.0**

## 功能总览

### 17 种重命名规则

插入文本 / 删除字符 / 删除文本 / 替换 / 正则替换 / 剔除字符 / 大小写 /
规范化 / 补零填充 / 序号 / 随机字符 / 重排片段 / 改扩展名 / 音译转换 /
日期重排 / 用户输入 / Lua 脚本

- 每条规则可独立启用/禁用，作用范围可选 **仅文件 / 仅文件夹 / 全部**
- 规则文本中可用元标签：`<FileName>` `<Size>` `<Width>` `<Height>` `<WidthAndHeight>`
  `<DateModified>` `<DateTimeOriginal>` `<Title>` `<Artist>` `<Album>` `<Year>` `<Genre>`
  `<TrackNo>` `<DurationSecs>` `<FileVersion>` `<ProductVersion>` `<Tracker>` `<NumFiles>`
  `<TotalSize>` 等（视频 MP4/MOV 与 AVI 按扩展名自动识别；Torrent/Html 直接读取；
  `<SHA256>` `<MD5>` 等哈希标签按需提取，大文件较慢）
- 正则规则基于 fancy-regex，带回溯上限（100 万步），灾难模式不会卡死
- Lua 脚本规则：默认沙箱（无 io/os/require），指令预算防死循环；
  脚本通过修改全局变量 `new_name` 输出结果
- 音译转换规则内置 4 张表：俄语→拉丁（ISO 9）、希腊→拉丁、全角→半角、URL Slug
- CSV 导出/导入：导出工作区列表（原名/新名/大小/类型，UTF-8 BOM Excel 直开）；
  导入文件路径列表快速填充

### GUI（renamer-gui.exe）

- 拖拽或对话框添加文件/文件夹，树形显示 + 目录折叠
- 每行勾选标记（全选/反选/全不选），只重命名勾选项
- 实时预览：新名绿色高亮，错误行红色 + 悬停提示
- 诊断面板：保留名 / 非法字符 / 重复目标 / 路径过长 / 文件夹移动阻断
- 执行前冲突自动修正（追加 ` (1)` 序号）
- **撤销**：每次执行写撤销日志（exe 旁 `undo\` 目录），一键逆序恢复
- 预设读写（RON 格式），支持命令行启动加载：
  `renamer-gui.exe <目录> <预设.ron>`
- 右键菜单：在资源管理器中显示 / 在终端打开 / 删除到回收站
- 设置持久化：主题 / 扫描开关 / 筛选词 / 上次目录 / 窗口大小
  （`%APPDATA%\renamer\settings.ron`）
- 深色 / 浅色主题切换

### CLI（renamer.exe）

```
renamer preview <dir> [--preset f.ron] [--recursive]   预览（不执行）
renamer rename  <dir> [--preset f.ron] [--recursive]   执行（写撤销日志）
renamer undo                                           撤销最近一次
renamer /list <dir>                                    列出文件
renamer /export <dir> <out.csv> [--preset f.ron]       导出列表 CSV
renamer --version
```

## 构建

依赖：Rust 1.85+（edition 2024），无外部工具链要求。

```
cargo build --release
```

一键打包便携 zip：

```
powershell -ExecutionPolicy Bypass -File tools\dist.ps1 -Version 0.1.0
```

产物：`dist\renamer-v0.1.0-win64.zip`（含 renamer.exe / renamer-gui.exe / README）

## 架构

Cargo workspace，7 个 crate：

| crate | 职责 |
|---|---|
| `renamer-core` | 领域模型 / 17 种规则纯函数 / 引擎管线（两阶段预览、校验、冲突修正、撤销日志） / 元标签桥 / 正则 |
| `renamer-script` | Lua 沙箱（mlua，指令预算钩子，`!Send` 单线程） |
| `renamer-services` | 目录扫描 / 预设 RON 读写 / 撤销日志读写 / 名称校验 |
| `renamer-platform` | Shell 集成（版本信息 / 回收站 / 资源管理器定位 / 终端） |
| `renamer-meta` | 元标签提取（日期 / 图像尺寸 / EXIF / 音频 lofty / 哈希） |
| `renamer-cli` | 命令行入口 |
| `renamer-gui` | egui 桌面入口 |

关键设计决策见 `docs/2026-12-06-041804-Rust批量重命名工具-完整设计文档.md`
（ADR-3 脚本沙箱、ADR-4 ReDoS 防护、ADR-5 撤销日志、ADR-8 两阶段预览等）。

## 测试

```
cargo test
```

- 31 个集成/单元测试：引擎管线 10 + 元标签 16（MP4/AVI/MKV/Torrent/Html/Office/EXIF/CSV/转写表/哈希流式） + UTF-8 中文安全 4 + 日期 1
- 多语言界面：不做（设计原则：工具保持简单）

## Roadmap

- [x] v0.1.0 — 核心闭环：17 规则 / 元标签 / 脚本 / 正则 / 撤销 / 预设 / 树形 / 设置持久化 / 便携包
- [x] v0.2.0 — 视频元标签（MP4/MOV/AVI 时长+分辨率）、Torrent、Html title、Translit 内置表、CSV 导入导出
- [x] v0.3.0 — MKV/WebM 元标签、Office 文档元标签（docProps）、EXIF 扩展（ISO/光圈/快门/GPS）、异步扫描+进度、规则上移/下移、多级撤销、CLI 过滤、exe 图标+版本资源、UTF-8 中文位置 panic 修复、哈希流式、正则错误提示、Serialize reset`r`n- [ ] v0.4 — 列排序/列宽持久化、BinarySign、UserInput 剪贴板注入`r`n- [ ] 多语言界面：不做（设计原则：工具保持简单）

> 设计原则：工具保持简单易用，不引入 AI 依赖（AI 智能命名建议已从规划中移除）。
