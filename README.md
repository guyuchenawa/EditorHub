# EditorHub

**EditorHub** 是一款体积不到 400 MB、开箱即用的轻量级全能创作与剪辑软件。它集成了**视频剪辑（Video）**、**音频修复与 MIDI 编曲（Audio）**、**图层图像绘制（Picture）**、**后台批量转码队列（Encoder）**以及**云端 AI 视频插件直连**，主打体积小巧、启动迅速、界面清爽。

---

## 为什么这么小、这么快？

- **原生音视频与音频内核**：视频解码/导出、实时混音、MIDI 合成、频谱修复和图像图层都直接由原生 C++20 与 FFmpeg 实现，运行效率高、内存占用低。
- **轻量化原生界面**：桌面界面由原生 Rust 直接绘制，不捆绑臃肿的浏览器内核（无 Electron/WebView），安装包仅约 44 MB，解压完整版仅约 101 MB。
- **AI 插件按需云端调用**：通过填写自己的模型 API Key 直接对接外部视频生成服务，不需要把动辄数 GB 的大模型塞进本地安装包，凭据保存在系统安全钥匙串中。

---

## 下载与安装（Windows x64）

前往 **[GitHub Releases](https://github.com/guyuchenawa/EditorHub/releases)** 下载最新版本 `v1.0.1`：

| 版本类型 | 文件名 | 大小 | 适合人群 |
| --- | --- | --- | --- |
| **安装版** | `EditorHub-1.0.1-win64-Setup.exe` | 约 44 MB | **推荐日常使用**：自带标准 Windows 图形安装向导，可自选安装路径、桌面/开始菜单快捷方式，并在系统“已安装的应用”中自带卸载入口。 |
| **完整便携版** | `EditorHub-1.0.1-win64-portable.zip` | 约 43 MB（解压约 101 MB） | **适合免安装 / U 盘携带**：内置主程序、全部 FFmpeg 运行库与插件模板，全新 Windows 电脑解压后双击 `EditorHub.exe` 即可直接运行。 |

> 下载后可使用同页面提供的 `SHA256SUMS.txt` 核对文件完整性。

---

## 基本操作指南

### 1. 启动主页、视频剪辑与常用快捷键
1. 启动软件后先进入 **Home Hub 主页**，可直接选择进入 **Video**、**Audio**、**Picture** 或 **Encoder** 工作区（也可直接拖入视频、音频、`.mid`、图片或 `.proj` 工程文件自动匹配进入），进入后随时可通过顶部左侧 **`Home`** 按钮或 **`[ Video | Audio | Picture | Encoder ]`** 无缝切换。
2. 在 **Video** 工作区点击 **+ Add Demo Clip** 或导入素材到轨道，拖动片段调整位置，或在右侧面板调整调色、蒙版与代理预览。

| 快捷键 | 功能 | 快捷键 | 功能 |
| --- | --- | --- | --- |
| `Space` | 播放 / 暂停 | `←` / `→` | 逐帧前后移动 |
| `V` | 选择与移动工具 | `Ctrl + Z` | 撤销 |
| `C` | 剃刀切割片段 | `Ctrl + Y` | 重做 |
| `B` | 波纹修剪（Ripple） | `Ctrl + S` | 保存工程文件 |
| `S` | 开启 / 关闭磁性吸附 | `Delete` | 删除选中片段 |

### 2. 音频、频谱修复与 MIDI 编曲
- 在顶部工具栏调整 **BPM**、**拍号** 与 **Metronome（节拍器）**，点击 **Piano Roll** 打开钢琴卷帘窗。
- 点击左侧钢琴键可实时试听发声，在网格中点击绘制或拖动音符、切换底部轨道编辑力度（`VEL`）或 **MIDI CC 自动化（`CC1` / `CC7` / `CC10` / `CC64`）**；支持导入/导出 `.mid`、切换内置合成器 / `.sf2` 音色库，并可一键 **Bounce -> Audio** 并轨为音频轨。
- 切换到顶部 **Audio** 工作区，支持导入/导出 `.wav`、查看频谱热力图、采样噪声降噪、框选频段修复并实时监测 LUFS 响度；切换到 **Picture** 工作区支持导入 PNG/JPG/BMP、多图层画笔/橡皮/矩形选区填充与清除、图层复制与调序、亮度/对比度/饱和度调整，并开启 **Live Link -> Video Timeline** 实时叠加到视频预览中。

### 3. 配置 AI 视频插件
1. 在右侧栏切换到 **AI Plugins** 标签，选择已加载的插件模板（内置 OpenAI 兼容模板）。
2. 填入你的 **API Key**（加密存入系统凭据管理器，不会写入工程文件）并选择文生视频或图生视频模式。
3. 输入提示词点击生成，时间轴会立即插入进度占位条，生成完成后自动替换为成品视频片段。

### 4. 导出成品与后台批量转码（Media Encoder）
- **即时导出**：在顶部菜单选择 **File -> Export Video + Audio/MIDI (.mkv)** 即可直接导出音画混合成品；MIDI 轨和图像画布也分别支持导出 `.mid`、`.wav`、`.png` 和 `.psd`。
- **发送到后台转码队列（Send to Encoder）**：在 Video / Audio / Picture 工作区点击 **Send to Encoder**，或切换到 **Encoder** 工作区直接拖入本地媒体文件，即可不阻塞剪辑预览地在后台多线程并发转码。
- **硬件编码自动优先与 10 套内置预设**：自动探测并优先调用 GPU/系统硬件编码器（`NVENC` / `QSV` / `AMF` / `Media Foundation`），无硬编时无缝回退软件编码；内置 10 套 JSON 预设（`H.264 1080p/4K`、`9:16 竖屏`、`ProRes 422 Proxy`、`WebM VP9`、`GIF`、`PNG 序列`、`WAV 24-bit`、`AAC`、`FLAC`），支持单源多输出（`+ Output`）、3D `.cube` LUT / 水印 / 时间码烧录、以及 **Watch Folders（监控文件夹）** 自动扫描入队。

---

## 开发者说明

```powershell
# 1. 拉取本地 FFmpeg 与单头文件 C++ 依赖
powershell -ExecutionPolicy Bypass -File scripts/setup_native_deps.ps1

# 2. 运行 C++ 与 Rust 全量测试
cmake -S cpp/nle-engine -B cpp/nle-engine/build -G Ninja -DCMAKE_BUILD_TYPE=Release
cmake --build cpp/nle-engine/build
ctest --test-dir cpp/nle-engine/build --output-on-failure
cargo test --workspace

# 3. 构建 Windows 安装包、完整便携包与 SHA256SUMS.txt
powershell -ExecutionPolicy Bypass -File scripts/package_windows.ps1
```

更多架构与开发规范文档：[ARCHITECTURE.md](ARCHITECTURE.md) · [PROGRESS.md](PROGRESS.md) · [RULES.md](RULES.md)
