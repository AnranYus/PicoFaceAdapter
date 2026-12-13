# PICO Face Adapter

**PICO Face Adapter** 是 Windows 上的面部与眼动追踪适配程序，面向 **PICO Connect (v20.6.7+)**：

- 采集面部追踪、原生 3D 眼动、毫米级瞳孔直径与瞳距（IPD）；
- **独立于 VRCFaceTracking (VRCFT)** 运行；
- 直接输出兼容 VRCFT Unified Expressions v2 的 VRChat OSC 参数。

---

## 构建与运行

```cmd
scripts\build.cmd
```

脚本依次执行 Rust 单元测试与 Release 构建，再发布 WinUI 3 前端，产物汇总到 `dist\`。需要 Rust stable、MSVC 与 Windows SDK，以及 .NET 8 SDK。

- 运行 `dist\PicoFaceAdapter.UI.exe` 打开控制面板；核心未运行时会自动拉起 `dist\pico-daemon.exe`。
- 也可以只运行 `dist\pico-daemon.exe`：Release 版没有控制台窗口，常驻系统托盘，双击托盘图标打开控制面板。
- 前端需要 .NET 8 Desktop Runtime；Windows App SDK 随程序部署。
- 日志位于 `%APPDATA%\pico-face-adapter\logs\daemon.log`。

---

## 架构概览

- **核心与前端双进程**：
  - **核心（Rust：`pico-daemon.exe` + `driver_pico_pipe_redirect.dll`）**：普通用户态，常驻托盘。负责：
    - UDP `29765` 面捕采集；
    - SteamVR 命名管道透明代理与眼动开启注入；
    - 眼面融合、瞳孔映射与三层调参管线；
    - VRChat OSC / OSCQuery 输出。
  - **前端（WinUI 3：`PicoFaceAdapter.UI.exe`）**：只依赖 IPC 契约，通过本地命名管道 `\\.\pipe\pico_face_adapter_ctl`（`[u32 LE 长度][IpcEnvelope]` Protobuf 帧）按需连接核心，使用控制 RPC 与订阅式遥测。页面包括概览、面部、眼动、预设、输出与设置。
- **VRCFT v2 参数直出**：通过 OSCQuery 自动发现，支持 VRCFT Unified Expressions v2 的 **Float** 与 **Binary-Encoded Bool** 参数，可选输出 VRChat 原生 `/tracking/eye/*`。
- **安全边界**：
  - 不接触游戏进程与反作弊；
  - 重定向驱动只在 `vrserver.exe` 内生效；
  - 核心未运行时，驱动回退到 PICO 原管道，不影响 SteamVR 的正常使用。

---

## 数据来源

| 数据 | 通道 | 频率 | 内容 |
| :--- | :--- | :---: | :--- |
| **面部表情与口型** | UDP `127.0.0.1:29866 → 29765`（912B） | 90 Hz | 52 个 ARKit/PICO Blendshape + 20 个语音 Viseme |
| **原生 3D 眼动** | 命名管道 `\\.\pipe\pico_connect_pipe`（经本地代理注入 40B 开启帧） | 90 Hz | 左右眼独立与组合的单位化右手系 3D 视线向量、世界空间组合视线（`KHR`）、2D 注视点、睁眼度 `0~1` |
| **瞳孔直径** | 同上（`EyeTrackingDataPICO`） | 90 Hz | 左右眼瞳孔直径（mm）与归一化瞳孔位置 |
| **瞳距（IPD）** | 同上（`IpdChangedEvent` + 左右眼 3D 位置） | 事件 / 90 Hz | 硬件 IPD 事件 + 每帧左右眼球中心距 |

---

## 目录

| 路径 | 说明 |
| :--- | :--- |
| [`docs/architecture.md`](./docs/architecture.md) | 架构设计：进程模型、子系统、信号处理算法、OSC 编码、IPC 契约、配置布局 |
| [`docs/protocol.md`](./docs/protocol.md) | PICO Connect 本地协议：UDP 面捕（模式 0/1/2、912B 帧、0..71 索引表）、主管道帧格式、眼动/瞳孔/IPD 事件、重定向机理 |
| [`docs/proto/`](./docs/proto/) | PICO `ps_rpc` 协议定义（7 份 `.proto`） |
| [`proto/ipc/adapter_ipc.proto`](./proto/ipc/adapter_ipc.proto) | 核心与前端之间的 IPC 契约 |
| [`core/`](./core/) | Rust Workspace：`pico-protocol` / `pico-engine` / `pico-osc` / `pico-ipc` / `pico-driver-mgr` / `pico-pipe-redirect` (DLL) / `pico-daemon` (EXE) |
| [`gui/`](./gui/) | WinUI 3 前端：`PicoFaceAdapter.Ipc`（契约生成的 C# 类型）/ `PicoFaceAdapter.UI` (EXE) |
| [`scripts/`](./scripts/) | `build.cmd` / `build.ps1` |
| [`probe/`](./probe/) | C++ 管道代理与重定向探针（不参与核心构建） |
