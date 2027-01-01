# ncnn vulkan CC

[![Release](https://img.shields.io/badge/Release-v3.14.0-2563EB)](https://github.com/MagicCheshireMeow/ncnn-vulkan-CC/releases)
[![Platform](https://img.shields.io/badge/Platform-Windows%2010%2F11%20x64-10B981)](#下载与运行)

**ncnn vulkan CC** 是面向 [ncnn-vulkan](https://github.com/nihui) 系列推理引擎的 Windows 桌面图形界面，使用 **Tauri 2 + Rust** 构建为单文件绿色程序，前端为纯静态 HTML / CSS / JavaScript。项目只负责 GUI 调度、参数构建、任务队列、下载与资产管理，不包含也不修改引擎本体。

项目源代码托管在 <https://github.com/MagicCheshireMeow/ncnn-vulkan-CC>，并同步镜像到 <https://cnb.cool/MagicCheshireMeow/ncnn-vulkan-CC>；发布版托管在 [GitHub Releases](https://github.com/MagicCheshireMeow/ncnn-vulkan-CC/releases) 与 [CNB Releases（备用下载源）](https://cnb.cool/MagicCheshireMeow/ncnn-vulkan-CC/-/releases)。

## 截图

![极简模式 · 浅色](screenshots/minimal-light.png)

![工作台模式 · 深色](screenshots/workbench-generate.png)

![资产中心 · 参考素材](screenshots/asset-center.png)

## 功能特性

- **双壳界面**：极简模式适合快速单次生成；工作台模式提供创作台、资产中心、任务队列、模型与引擎、技能库、日志与完整设置。
- **系统原生文件选择**：模型目录、输出文件、参考素材、CLI 程序等所有文件/目录/保存路径选择均调用 Windows 系统原生资源管理器对话框，不再使用自绘文件浏览器；极简模式设置入口统一保留在左侧底部状态按钮。
- **最小化到托盘**：关闭窗口时提供「取消 / 最小化到托盘 / 退出并关闭」三选，并按队列实际状态说明哪些任务会自动恢复；最小化到托盘后生成与下载任务在后台继续运行（后端看门狗接管队列推进，不依赖页面定时器），左键点击托盘图标恢复主窗口，右键菜单可显示主窗口或退出；托盘不可用时自动降级为直接退出提示；程序为单实例，重复启动会激活已有窗口。
- **双引擎管理**：支持 `MiniMax H3 Video`（文生视频 / 首尾帧 / 多模态参考 Ref2VA 等）与 `MiniMax H3 Image`（文生图 / 编辑），自动检测外部 CLI 版本、Vulkan 设备与模型状态。
- **生成任务队列**：串行队列、配置快照、暂停 / 继续 / 停止 / 重试 / 删除、重启恢复、输出打开；极简模式内置任务队列抽屉。
- **资产中心**：作品、参考素材、提示词、模型与配方四个分区；支持参考素材多选导入、分类、备注、搜索筛选、批量移除与缩略图，并可在创作台直接调用素材库。
- **技能库与 LoRA**：`skills/<id>/` 下的 `SKILL.md + skill.json` 技能配方（内置 5 个 H3 示例技能），支持新建 / 导入 ZIP、文件夹、单文件 / 链接安装 / 导出；递归扫描模型目录中的 `.safetensors` LoRA 并传入 `--lora` / `--lora-scale`。
- **下载与更新**：CLI 程序与模型多源下载、断点续传、SHA-256 校验、并发数控制与磁盘空间预检。
- **软件自更新**：每次启动自动检查更新，发现新版本弹出「取消 / 自动更新 / 手动下载」对话框，标题栏版本号旁以绿色圆点提醒；关于窗口内置检查更新、下载进度、SHA-256 校验与重启替换；默认使用 GitHub Releases，检查或下载失败时自动回退 CNB Releases。
- **关于与反馈**：关于窗口展示项目简介与版本号，并提供 GitHub 与 CNB 项目地址作为反馈和建议入口；下方附打赏支持二维码。
- **界面规范**：极简 / 工作台双壳、系统 / 浅色 / 深色三态主题、语义化颜色 token、无外部资源与前端框架依赖。

## 下载与运行

前往 [GitHub Releases](https://github.com/MagicCheshireMeow/ncnn-vulkan-CC/releases) 或 [CNB Releases（备用下载源）](https://cnb.cool/MagicCheshireMeow/ncnn-vulkan-CC/-/releases) 下载最新版本。每个 Release 中的主程序资产文件名恒定为 **`ncnn vulkan CC.exe`**（GitHub 上传时可能将空格规范化为 `.`，页面上显示为 `ncnn.vulkan.CC.exe`；软件自更新同时识别两种名称，并在更新时保持本地 exe 文件名和目录不变）。

| 资产 | 说明 |
| --- | --- |
| `ncnn vulkan CC.exe` | Windows x64 单文件主程序（绿色免安装） |
| `SHA256SUMS.txt` | 发布资产 SHA-256 校验清单 |

使用步骤：

1. 下载 `ncnn vulkan CC.exe` 到任意目录并双击运行（首次需要系统已安装 WebView2 Runtime；Windows 11 默认自带，Windows 10 可在缺少时按引导安装）。
2. 在「模型与引擎」页面检查 / 下载对应的 `h3-ncnn-vulkan` 或 `h3image-ncnn-vulkan` CLI 与模型，或手动指定已有目录。
3. 创作台填写提示词与参数，直接生成或加入队列；可在「关于」窗口检查软件本身更新。
4. 可对照 `SHA256SUMS.txt` 校验下载文件完整性（PowerShell：`Get-FileHash ".\ncnn vulkan CC.exe" -Algorithm SHA256`）。

系统要求：

- Windows 10 / 11 x64，已安装 Microsoft Edge WebView2 Runtime。
- 至少一块支持 Vulkan 的显卡；具体显存 / 内存建议取决于所选引擎、分辨率和时长。
- 生成引擎与模型权重不随本程序分发，需要通过网络下载或复用已有目录；上游推理引擎的算力与许可要求由对应项目决定。

## 从源码构建

前置条件：

- Rust 工具链（stable，`x86_64-pc-windows-msvc`）。
- Visual Studio Build Tools（MSVC v143/v144 与 Windows 10/11 SDK），请在 Visual Studio 开发者命令行或已配置 `INCLUDE` / `LIB` 的环境中构建。

```powershell
git clone https://github.com/MagicCheshireMeow/ncnn-vulkan-CC.git
cd ncnn-vulkan-CC
powershell -ExecutionPolicy Bypass -File .\build.ps1
```

`build.ps1` 会执行 `cargo build --release --features custom-protocol`，并将生成的 `src-tauri\target\release\h3-app.exe` 复制为固定名称 `dist\ncnn vulkan CC.exe`。版本号以 `src-tauri\src\constants.rs` 的 `VERSION` 为唯一来源，并同步到 `Cargo.toml`、`Cargo.lock`、`src-tauri\tauri.conf.json` 与 Windows 文件属性。

## 软件更新机制

- **默认源**：GitHub Releases API（`https://api.github.com/repos/MagicCheshireMeow/ncnn-vulkan-CC/releases/latest`）。
- **备用源**：GitHub 不可达、API 失败或最新 Release 缺少必要资产时，自动回退 CNB Releases（`https://cnb.cool/MagicCheshireMeow/ncnn-vulkan-CC/-/releases/latest`）。
- **资产校验**：先下载 `SHA256SUMS.txt`，再下载 exe 并边下边计算 SHA-256；大小或 SHA-256 不匹配会自动尝试下一下载地址。GitHub 元数据成功但 GitHub 下载失败时同样会尝试 CNB 备用地址。
- **替换重启**：校验通过后点击「重启并更新」，程序会写出 PowerShell 助手，等待旧进程退出后备份并替换当前 exe，再重新启动新版本（保留当前 exe 路径与文件名）。更新期间如存在生成或下载任务，会提示任务结束后再更新。

## 项目结构

```text
.
├── frontend/                  # 纯静态前端（index.html / styles.css / app.js）
│   └── assets/                # 应用图标与打赏二维码 pay-qr.svg
├── src-tauri/                 # Tauri 2 + Rust 单二进制后端
│   ├── src/                   # 命令、下载、队列、引擎、更新等模块
│   ├── capabilities/          # 最小权限集
│   ├── icons/                 # 应用图标
│   ├── Cargo.toml
│   ├── Cargo.lock
│   └── tauri.conf.json
├── screenshots/               # README 展示截图
├── build.ps1                  # 一键构建脚本
└── README.md
```

`src-tauri/target/`、`dist/` 与本地日志属于构建产物，已通过 `.gitignore` 排除，不提交到源码仓库。

## 配置与数据文件

程序以 exe 所在目录为应用根目录，配置与运行数据保存在 exe 同目录：

| 文件 / 目录 | 说明 |
| --- | --- |
| `ncnn vulkan CC-config.json` | 应用配置（窗口、主题、引擎路径、下载源等） |
| `generation-queue.json` | 生成任务队列历史与待执行快照 |
| `download-tasks.json` | 程序 / 模型下载任务与断点信息 |
| `skills/<id>/` | 技能库（`SKILL.md` 与 `skill.json` 配方） |
| `models/` | 默认模型与 LoRA 扫描目录 |

- 队列与下载任务的持久化文件相互独立；损坏时降级为空并记录诊断日志，不阻断启动。
- 中文等非 ASCII 文件路径会由程序自动代理为临时 ASCII 路径再交给外部 CLI，避免 CLI 崩溃。

## 注意事项与限制

- 本项目只做 GUI，不打包、不修改上游推理引擎和模型权重；引擎与模型需通过界面下载或自行准备。
- 外部引擎 `h3-ncnn-vulkan` / `h3image-ncnn-vulkan` 的算法、模型和许可协议归上游作者及对应模型仓库所有。
- 自动更新要求当前 exe 所在目录可写且没有正在运行的生成 / 下载任务；如果目录只读，请手动从 Releases 下载覆盖。
- 软件主要面向 Windows 10 / 11 x64，其他平台未做运行验证。

## 打赏支持

如果这个项目对你有帮助，欢迎使用支付宝或微信扫码打赏，支持项目持续迭代改进~

<p align="center">
  <img src="frontend/assets/pay-qr.svg" alt="打赏二维码" width="220" height="220">
</p>

## 相关项目

- [ncnn-vulkan 系列（作者 nihui）](https://github.com/nihui) —— 上游推理引擎
- [Tauri 2](https://tauri.app/) —— 桌面应用框架
- [Rust](https://www.rust-lang.org/) —— 后端实现语言
