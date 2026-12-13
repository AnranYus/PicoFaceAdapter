# PICO Face Adapter 架构设计

协议细节见 [`protocol.md`](./protocol.md)。

---

## 1. 产品目标与技术决策

**PICO Face Adapter** 是 Windows 11 上的面部与眼动追踪适配程序，直接对接本地 PICO Connect（v20.6.7+），独立于 VRCFaceTracking (VRCFT) 运行。它采集 90 Hz 面捕与原生 3D 眼动、毫米级瞳孔直径和瞳距（IPD），经过可调的信号处理后，以兼容 VRCFT Unified Expressions v2 的参数直接输出到 VRChat OSC。

| 维度 | 方案 | 理由 |
| :--- | :--- | :--- |
| **核心语言** | **Rust**（单一 Workspace，同时产出 `pico-daemon.exe` 与 `driver_pico_pipe_redirect.dll`） | 无 GC 抖动、常驻内存小、原生支持 Windows Overlapped I/O，驱动可做成最小依赖的 `cdylib` |
| **进程模型** | **核心与前端双进程**（`pico-daemon.exe` + 前端进程） | 前端的启动、关闭与崩溃都不影响 SteamVR 管道和 OSC 输出；前端关闭后不占显存 |
| **核心生命周期** | **普通用户态后台进程 + Win32 托盘** | 可独立运行，也可由前端按需拉起；支持开机自启；日常使用不需要 UAC |
| **核心 ↔ 前端通信** | **Windows Named Pipe** `\\.\pipe\pico_face_adapter_ctl` + **Protobuf** | 不占用本地 TCP 端口；契约由 `proto/ipc/adapter_ipc.proto` 定义，前端可用任意语言实现 |
| **前端** | **WinUI 3**（Windows App SDK 1.7，非打包部署，C# / .NET 8），`PicoFaceAdapter.UI.exe` | Fluent 原生外观与 Mica 材质；只依赖 IPC 契约，与核心代码完全隔离 |
| **下游输出** | **VRChat OSC**（UDP，默认 `127.0.0.1:9000`）+ **OSCQuery** 自动发现 | 取代 VRCFT；支持 VRCFT v2 **Float** 与 **Binary-Encoded Bool** 参数，可选输出 VRChat 原生眼动参数 |
| **调参** | **三层调参（全局 → 区域 → 单通道）+ 眼动/瞳孔专项控制** | 覆盖死区、曲线、增益偏移、限幅、One-Euro 平滑、左右对称，以及注视联动、眨眼冻结、瞳孔映射与眼睑融合 |
| **预设** | **多预设 + 按 VRChat Avatar ID 自动切换** | 收到 `/avatar/change` 时切换到绑定的预设 |
| **配置持久化** | **JSON**（`%APPDATA%\pico-face-adapter\`） | 可读、可备份、可导入导出 |
| **SteamVR 驱动管理** | **核心内置安装 / 卸载 + 自动回退** | 安全读写 `openvrpaths.vrpath`；重定向驱动只在 `vrserver.exe` 内生效；核心未运行时直连 PICO 原管道 |

---

## 2. 系统拓扑与数据流

```mermaid
flowchart TB
    subgraph PICO["PICO Connect 本地服务"]
        SVC["PICO Streaming Service.exe"]
    end

    subgraph STEAMVR["SteamVR 进程 (vrserver.exe)"]
        REDIR["driver_pico_pipe_redirect.dll\n(Rust cdylib / loadPriority=2000)\nCreateFileA/W IAT Hook\n仅 vrserver.exe 生效"]
        PICODRV["driver_pico.dll + ps_base.dll"]
        REDIR -. "核心未运行时回退\n\\\\.\\pipe\\pico_connect_pipe" .-> SVC
        PICODRV -- "重定向连接" --> REDIR
    end

    subgraph CORE["核心守护进程: pico-daemon.exe (Rust / 托盘常驻)"]
        UDP["UDP 采集\n127.0.0.1:29765\n52 BS + 20 Viseme"]
        PROXY["Overlapped Named Pipe 代理\n\\\\.\\pipe\\pico_connect_pipe_proxy\n眼动开启注入 / 眼动事件剥离\nIPD 旁路读取"]
        ENGINE["信号处理引擎\n眼面融合 / 瞳孔映射 / 眨眼冻结\n三层调参 / One-Euro / UE v2 映射"]
        OSC["VRChat OSC & OSCQuery\n自动发现 / Float + Binary-Bool\n/avatar/change 监听 / Bundle 差量发送"]
        IPC_SRV["控制与遥测服务端\n\\\\.\\pipe\\pico_face_adapter_ctl\n4B-LE 长度 + Protobuf"]
        TRAY["Win32 托盘\n暂停追踪 / 拉起前端 / 安全退出"]

        UDP --> ENGINE
        PROXY -->|"EyeTrackingDataEvent\n+ IpdChangedEvent"| ENGINE
        ENGINE --> OSC
        ENGINE -. "有订阅者时推送遥测" .-> IPC_SRV
        IPC_SRV <-->|"热更新参数 / 预设 / 校准"| ENGINE
    end

    subgraph FRONT["前端进程: PicoFaceAdapter.UI.exe (WinUI 3 / 按需启动)"]
        CLIENT["IPC 客户端\nNamed Pipe + Protobuf"]
    end

    subgraph VRC["VRChat"]
        VRC_OSC["OSC UDP (默认 9000)\nOSCQuery HTTP / mDNS"]
    end

    SVC -->|"UDP 912B @ 90 Hz"| UDP
    SVC <-->|"\\\\.\\pipe\\pico_connect_pipe"| PROXY
    REDIR <-->|"\\\\.\\pipe\\pico_connect_pipe_proxy"| PROXY
    OSC <-->|"OSC / OSCQuery"| VRC_OSC
    IPC_SRV <-->|"Named Pipe（本机）"| CLIENT
```

### 架构不变量

1. **前端不影响 VR 会话**：前端退出后，核心照常运行眼面采集、管道透传与 OSC 输出。没有遥测订阅者时，核心不做遥测序列化。
2. **不拖垮 SteamVR**：核心未运行时，重定向驱动回退到原管道 `\\.\pipe\pico_connect_pipe`。代理运行时，非眼动帧全部原样双向透传；任何一帧无法解码时，该会话余下的数据全部原样透传。
3. **不接触游戏进程**：不注入 VRChat、不读游戏内存。对外交互只有 PICO Connect 本地 IPC、SteamVR 驱动接口，以及 VRChat 官方 OSC / OSCQuery。

---

## 3. 仓库结构

```text
pico-face-adapter/
├── README.md
├── docs/
│   ├── architecture.md
│   ├── protocol.md
│   └── proto/ps_rpc/                    # PICO ps_rpc 协议定义，由 pico-protocol 编译
├── proto/
│   └── ipc/adapter_ipc.proto            # 核心 <-> 前端 IPC 契约
├── core/                                # Rust Workspace
│   ├── Cargo.toml
│   └── crates/
│       ├── pico-protocol/               # 协议层：UDP 912B 解析、5B 管道帧编解码、ps_rpc 消息、开启帧构造、速率工具
│       ├── pico-engine/                 # 算法层（无 IO）：眼动/瞳孔处理、三层调参、One-Euro、UE v2 映射
│       ├── pico-osc/                    # 输出层：OSC 编码、OSCQuery HTTP + mDNS、Avatar 参数规划与差量编码
│       ├── pico-driver-mgr/             # SteamVR 驱动注册管理（openvrpaths.vrpath）
│       ├── pico-ipc/                    # IPC 契约绑定、帧读写、管道 DACL
│       ├── pico-daemon/                 # 可执行核心：运行时、管道代理、UDP 采集、配置存储、托盘
│       └── pico-pipe-redirect/          # cdylib：driver_pico_pipe_redirect.dll（仅依赖 windows-sys）
├── gui/                                 # WinUI 3 前端
│   ├── PicoFaceAdapter.Ipc/             # 由 adapter_ipc.proto 生成的 C# 契约类型
│   └── PicoFaceAdapter.UI/              # PicoFaceAdapter.UI.exe
│       ├── Core/                        # 管道客户端、会话状态、编辑提交、文案映射
│       ├── Controls/                    # 电平表、传递曲线、眼位、瞳孔标尺等自绘控件
│       ├── Pages/                       # 概览 / 面部 / 眼动 / 预设 / 输出 / 设置
│       └── Themes/Styles.xaml           # 浅色、深色、高对比度主题资源
├── scripts/                             # build.cmd / build.ps1
└── probe/                               # C++ 管道代理与重定向探针（不参与核心构建）
```

`pico-protocol` 与 `pico-engine` 是纯计算库，不依赖操作系统，可直接用二进制样本做离线测试。

---

## 4. 子系统设计

### 4.1 SteamVR 管道重定向驱动（`pico-pipe-redirect`）

1. **宿主进程白名单**：
   - 入口处检查宿主进程名。只有宿主是 `vrserver.exe` 时，才以 `GET_MODULE_HANDLE_EX_FLAG_PIN` 锁定自身、注册 `LdrRegisterDllNotification` 并安装 IAT Hook。
   - 被 `steam.exe`、`vrmonitor.exe` 等进程加载时直接返回 `VRInitError_Init_HmdNotFound (108)`，不锁定自身，因此 DLL 文件可以被覆盖或卸载。
2. **加载顺序**：
   - `driver.vrdrivermanifest` 声明 `"redirectsDisplay": true` 与 `"hmd_presence": ["*.*"]`；`resources/settings/default.vrsettings` 声明 `"loadPriority": 2000`，高于 VirtualDesktop（`1000`）与 `driver_pico`（`0`）。
   - `IServerTrackedDeviceProvider::Init()` 安装 Hook 后返回 `VRInitError_Init_HmdNotFound (108)`，SteamVR 随后加载 `driver_pico.dll`。
3. **Hook 范围**：监听 `ps_base.dll` 的加载事件，同时扫描已加载的模块；替换 `ps_base.dll` IAT 中的 `KERNEL32.dll!CreateFileA` 与 `CreateFileW`。
4. **自动回退**：
   - 目标为 `\\.\pipe\pico_connect_pipe` 时，先以原有的访问标志（含 `FILE_FLAG_OVERLAPPED`）打开 `\\.\pipe\pico_connect_pipe_proxy`。
   - 打开失败时，调用原始 `CreateFileA/W` 直连 `\\.\pipe\pico_connect_pipe`。

### 4.2 核心守护进程（`pico-daemon`）

1. **管道权限（DACL）**：
   - `PICO Streaming Service.exe` 可能以高完整性级别（High IL）拉起 `vrserver.exe`，而 `pico-daemon.exe` 运行在 Medium IL。
   - 代理管道 `\\.\pipe\pico_connect_pipe_proxy` 授权给 **所有者 + 交互式用户 + `BUILTIN\Administrators` + `SYSTEM`**，High IL 的 `vrserver.exe` 可以连入。
   - 控制管道 `\\.\pipe\pico_face_adapter_ctl` 授权给 **所有者 + `BUILTIN\Administrators` + `SYSTEM`**。
2. **Overlapped 双工代理**：
   - 代理管道的创建参数与 PICO 服务一致：`PIPE_ACCESS_DUPLEX | FILE_FLAG_OVERLAPPED`、字节流模式、2 MiB 收发缓冲区。
   - 连接上游 `\\.\pipe\pico_connect_pipe` 时，遇到 `ERROR_PIPE_BUSY` 会在 2 秒内重试。
   - 按 5 字节帧头（`u8 channel` + `u32 BE payload_len`）切分帧，并解析 `ps_rpc` 负载：
     - **会话活跃信号**：下行流中出现短事件名 `"DevicePoseEvent"`。
     - **眼动开启注入**：会话活跃后，向 PICO 服务写入 40 字节的 `ChangeEyeTrackingStateEvent { enable_flag: true }` 帧。在收到含 `pico` 字段的 `EyeTrackingDataEvent` 之前，每 1.2 秒重试一次，最多 5 次。超过 600 ms 没有眼动帧即视为空闲，此后的下一个 `DevicePoseEvent` 会再次触发注入。
     - **眼动剥离**：`EyeTrackingDataEvent` 解码后送入引擎，并且不转发给 `driver_pico.dll`。
     - **IPD 旁路**：读取 `IpdChangedEvent` 中的硬件 IPD 后，原帧照常透传。
     - **解码失败降级**：任何一帧无法解码时，该会话余下的字节全部原样透传。
   - 代理同一时间只维护一条转发链路。连接断开时重置会话状态，SteamVR 重启不需要重启核心。
3. **UDP `29765` 面捕采集**：
   - 绑定 `127.0.0.1:29765`，校验 `magic == 0x3300`、`version == 0x02` 与 912 字节帧长，提取纳秒时间戳、52 个 Blendshape 与 20 个 Viseme。
   - 端口被占用时每 3 秒重试，失败原因通过 `DaemonStatus.pico_udp_error` 上报。
   - 超过 600 ms 没有收到包即标记为空闲。
4. **管线时钟**：每个 UDP 面捕帧驱动一次管线。UDP 空闲时，改由原生眼动帧驱动。
5. **进程生命周期**：
   - 通过命名互斥体 `Local\PicoFaceAdapterDaemonSingleInstance` 保证单实例（`--allow-multiple` 可跳过）。`--no-tray` / `--headless` 关闭托盘。
   - Release 构建是 GUI 子系统进程，不打开控制台窗口。
   - 开机自启写入 `HKCU\Software\Microsoft\Windows\CurrentVersion\Run` 的 `PicoFaceAdapterDaemon` 值。
   - 启动时把同目录下的 `driver_pico_pipe_redirect.dll` 复制到驱动目录（§4.8）。
6. **托盘**：
   - 双击托盘图标，或选择“Open Control Panel”，会启动与 `pico-daemon.exe` 同目录的前端程序 `PicoFaceAdapter.UI.exe`（`tray.rs` 的 `FRONTEND_EXE_NAME`）；前端不存在时不显示该菜单项。
   - “Pause/Resume Tracking”与 IPC 的 `SetTrackingEnabled` 走同一入口。
   - 退出时，若 SteamVR 正通过代理连接，会先弹出确认框，与 IPC 的 `ShutdownDaemon` 规则一致。

### 4.3 信号处理引擎（`pico-engine`）

```mermaid
flowchart LR
    RAW_F["UDP 29765\n52 BS + 20 Viseme"] --> FUSE["1. 眼面融合 & 有效门控"]
    RAW_E["原生眼动\n3D Gaze / Pupil mm\nOpenness / IPD"] --> FUSE
    FUSE --> EYE_PIPE["2A. 眼动/瞳孔处理\n零点校准 / 联动 / 眨眼冻结\n瞳孔映射 / 眼睑融合 / IPD"]
    FUSE --> FACE_MAP["2B. 72ch -> UE v2\n通道映射"]
    EYE_PIPE --> TUNE["3. 三层调参\n全局 -> 区域 -> 单通道\n死区 / 曲线 / 增益偏移 / 限幅 / One-Euro"]
    FACE_MAP --> TUNE
    TUNE --> OUT["UE v2 Frame\n(Raw + Tuned 双快照)"]
```

所有输入数值先做有限值检查：非有限的睁眼度视为 `1.0`（睁眼），滤波器遇到非有限输入时保持上一次的输出，配置里的非有限值回落到默认值。

#### A. 眼动与瞳孔

1. **注视源**（`GazeSourceMode`：`Auto` / `NativeOnly` / `UdpOnly`，默认 `Auto`）：
   - 原生源使用 `EyeTrackingDataPICO` 左右眼的单位化右手系向量 `(x, y, z)`（`+X` 右、`+Y` 上、`-Z` 前）：
     $$\text{yaw} = \operatorname{atan2}(x, -z), \qquad \text{pitch} = \operatorname{atan2}\left(y, \sqrt{x^2 + z^2}\right)$$
     再减去零点偏移、除以视场半角（默认水平 $35^\circ$、垂直 $28^\circ$，范围 $5^\circ$–$85^\circ$）、乘以增益（`yaw_gain` / `pitch_gain`，0–3，默认 1），按需反转，映射到 $[-1, 1]$。
   - `Auto` 模式下，原生眼动不可用时改用 UDP `29765` 的 `EyeLookIn/Out/Up/Down` Blendshape 合成注视。当前生效的来源通过 `DaemonStatus.active_gaze_source` 上报。
2. **零点校准**：在指定时长内（默认 500 ms，范围 100–5000 ms）采样注视，求平均 yaw/pitch 作为零点偏移，写入当前预设。
3. **汇聚与左右眼联动**：
   - 左右眼水平差值先乘以汇聚增益 `convergence_gain`（0–2，默认 1）。
   - 联动模式（`GazeSyncMode`）：
     - `Independent`：左右眼独立输出。
     - `Soft`（默认）：从组合视线向单眼视线插值，比例为 `soft_sync_blend`（0 等同 `Hard`，1 等同 `Independent`，默认 0.45）。
     - `Hard`：左右眼共用组合视线。
4. **眨眼注视冻结**：
   - 双眼平均闭眼度达到进入阈值（默认 `0.65`，范围 0.2–0.99），或注视无效时，锁定最后的有效注视。
   - 闭眼度降到退出阈值（默认 `0.45`，范围 0.05 至进入阈值，与进入阈值构成回滞）以下且注视有效后，在 `blink_unfreeze_ms`（默认 60 ms，范围 0–300 ms）内线性过渡到最新视线。
5. **瞳孔直径**：
   - **有效性门控**：单眼满足 `pose_status != 0 && pupil_mm > 0.5` 时才采样。双眼都有效时，按 `pupil_average_lr` 取均值或取左眼。
   - **掉帧保持**：无有效样本时，保持最后的有效值 `pupil_dropout_hold_secs`（默认 3 s，范围 0–10 s），之后缓慢回到手动区间的中点。
   - **映射模式**（`PupilMappingMode`）：
     - `AutoCalibrate`（默认）：自适应区间。观测值超出区间时立即扩展，未超出时边界缓慢向内收拢。区间跨度不小于 `pupil_auto_min_span_mm`（默认 0.8 mm，范围 0.2–4 mm）。
     - `ManualRange`：手动毫米区间（默认 `[2.2, 5.0] mm`；下限 1–7 mm，上限为下限 + 0.1 mm 至 8 mm）。
     - `FixedOverride`：固定输出 `pupil_fixed_value`（0–1）。
     - `BiasScale`：在 `AutoCalibrate` 结果上乘以 `pupil_scale`（0–3，默认 1）并加上 `pupil_bias`（−1–1，默认 0）。
   - 标定操作（`PupilCalibrationOp`）：重置自适应区间、以当前值设为下限、以当前值设为上限。设下限或上限时，若区间会倒置（跨度小于 0.1 mm），则拒绝并返回 `INVALID_RANGE`。
6. **眼睑来源**（`EyelidSourceMode`）：
   - `UdpOnly`：使用面捕 Blendshape。
   - `NativeOnly`：使用 `1 - openness`。
   - `Blended`（默认）：按 `eyelid_native_weight`（默认 0.5，范围 0–1）在两者之间线性插值。
7. **瞳距（IPD）**：
   - 硬件 IPD 取自 `IpdChangedEvent`。
   - 实时 IPD 取左右眼 3D 位置的欧氏距离：距离大于 1 时按毫米处理，否则视为米并换算为毫米；只接受 40–90 mm 的值，并做指数平滑。

#### B. 三层面部调参

- **继承结构**：
  1. **Global**：全局默认参数。
  2. **Region**：7 个区域（`Eyes`、`Brows`、`Cheeks`、`Nose`、`Mouth`、`Jaw`、`Tongue`）。`override_enabled = false` 时继承全局层。
  3. **Channel**：每个 UE v2 通道各一层。`override_enabled = false` 时继承所在区域层。开启左右对称联动后，修改一侧会同时镜像到对侧通道。
- **单通道变换顺序**（输入 $x$，单极通道 $[0, 1]$，双极通道 $[-1, 1]$ 保留符号）：
  1. **Deadzone**：$|x| \le d \Rightarrow 0$，否则 $\operatorname{sgn}(x)\cdot\frac{|x|-d}{1-d}$。
  2. **Curve**：`Linear`、`Gamma`（$|x|^\gamma$）或 `SCurve`（按 `s_strength` 混合 smoothstep）。
  3. **Gain & Offset**：$y = x \cdot g + b$。
  4. **Clamp**：截断到 $[c_{\min}, c_{\max}]$。
  5. **One-Euro**：参数 `(min_cutoff, beta, d_cutoff)`，默认 `(1.8, 0.08, 1.0)`；滤波结果再截断一次。
- **参数范围**：生效前逐项截断，非有限值回落到默认值。

| 参数 | 范围 | 默认 |
| :--- | :--- | :--- |
| `deadzone` | 0–0.5 | 0.01 |
| `gain` | 0–5 | 1 |
| `offset` | −1–1 | 0 |
| `clamp_min` | 单极 0–1，双极 −1–1 | −1（单极通道生效为 0） |
| `clamp_max` | `clamp_min`–1 | 1 |
| `gamma` | 0.1–5 | 1 |
| `s_strength` | 0–1 | 0.5 |
| `min_cutoff` | 0.05–30 Hz | 1.8 |
| `beta` | 0–5 | 0.08 |
| `d_cutoff` | 0.05–30 Hz | 1.0 |

### 4.4 VRChat OSC 与 OSCQuery（`pico-osc`）

1. **OSCQuery**：
   - **本机服务**：在 `127.0.0.1` 的临时端口上提供 OSCQuery HTTP JSON 服务（`HOST_INFO` 与参数树，声明 `/avatar/change`）和 OSC UDP 接收端口，并通过 mDNS（`_oscjson._tcp.local.`、`_osc._udp.local.`）广播。
   - **发现 VRChat**：通过 mDNS 查找名称含 `VRChat-Client` 的 `_oscjson._tcp` 服务。只接受地址属于本机的服务，并统一使用 `127.0.0.1` 连接；从其 `HOST_INFO` 读取 OSC 端口（读取失败时用 `9000`），再拉取 `/avatar` 参数树。
   - 关闭自动发现时，使用设置中的手动主机与端口。
2. **Avatar 参数规划**：
   - 收到 `/avatar/change` 或重新发现 VRChat 时，解析参数树，只为 Avatar 实际声明的参数建立发送计划。
   - **前缀优先级**：`/avatar/parameters/FT/v2/` > `/avatar/parameters/v2/` > `/avatar/parameters/`。同一个通道只采用优先级最高的那一个前缀。
   - **Float 参数**：`<前缀><Name>`。
   - **Binary-Encoded Bool 参数**：`<Name>1/2/4/8/16` 位平面（1–5 位），可选 `<Name>Negative` 符号位。按存在的位数量化，只发送翻转的位。
   - **VRChat 原生眼动**（可选）：`/tracking/eye/LeftRightPitchYaw` 与 `/tracking/eye/EyesClosedAmount`，使用调参后的注视与闭眼度。
3. **发送策略**：
   - 发送频率 `osc_send_rate_hz` 默认 60 Hz，范围 10–120 Hz，按截止时间限频。
   - Float 参数变化小于 `0.002` 时不发送；Bool 位只发送翻转的部分。同一帧的所有变更打包为一个 OSC `#bundle`。
   - Avatar 切换时发送一次全量同步帧，此后每 5 秒全量同步一次。
4. **Avatar 名称与驱动通道**：
   - **本地配置**：只读扫描 VRChat 写在 `%USERPROFILE%\AppData\LocalLow\VRChat\VRChat\OSC\usr_*\Avatars\avtr_*.json` 的 OSC 配置（UTF-8，可带 BOM），读取 `id`、`name` 与带 `input` 的参数。同一 Avatar 出现在多个用户目录时取修改时间最新的一份。对这些参数按当前的 Binary-Encoded Bool 开关建立发送计划，计划中的参数个数即该 Avatar 的面部参数数。
   - **名称**：Avatar 切换时按 ID 查找名称；VRChat 尚未写出配置时，在下一次发送计划更新时再查一次。
   - **驱动通道**：把发送计划中每个参数映射回它依赖的 UE 通道。组合参数（如 `BrowExpressionLeft`、`EyeLidExpandedSqueezeRight`、`CheekPuffSuck`）的依赖由引擎映射逐通道探测得出：在若干基准值下单独扰动一个通道，输出随之变化即视为依赖。启用原生眼动时，加入双眼注视与闭眼通道。尚未取得 Avatar 参数树时，按 `/avatar/parameters/v2/` 全量 Float 的默认计划计算。

### 4.5 核心 ↔ 前端 IPC 契约（`proto/ipc/adapter_ipc.proto`）

- **通道**：`\\.\pipe\pico_face_adapter_ctl`，全双工，允许多个客户端同时连接。
- **帧格式**：`[u32 little-endian payload_len][Protobuf IpcEnvelope]`，整帧一次写出。`payload_len` 为 0 或超过 4 MiB 视为协议错误，连接随即关闭。
- **关联**：请求与响应通过 `IpcEnvelope.request_id` 对应；服务端推送事件的 `request_id = 0`。
- **响应**：`Response.ok = false` 时，`error_code` 取值为 `BAD_REQUEST`、`NOT_FOUND`、`INVALID_JSON`、`INVALID_RANGE`、`IO_ERROR`、`DELETE_FAILED`、`DRIVER_ERROR`、`AUTOSTART_FAILED`、`NATIVE_EYE_INACTIVE`、`STEAMVR_ACTIVE` 之一。
- **请求**：

| 类别 | 请求 | 语义 |
| :--- | :--- | :--- |
| 状态 | `GetDaemonStatus`、`GetChannelCatalog`、`SetTrackingEnabled` | 状态快照；UE v2 通道表（`id`、名称、区域、单/双极、对称通道，没有对称通道时为 `-1`）与 72 个原始通道表；追踪总开关 |
| 预设 | `ListProfiles`、`GetProfile`、`SaveProfile`、`DeleteProfile`、`SetActiveProfile`、`ImportProfileJson`、`ExportProfileJson` | `SaveProfile` 的 `id` 为空时新建预设，由核心分配 UUID；默认预设 `default` 不可删除；删除当前激活的预设后回到 `default`；`SetActiveProfile` 会持久化，下次启动沿用 |
| 热调参 | `PatchTuningLayer`、`PatchEyeTuning`、`SetSymmetryLink` | 修改当前激活的预设，立即生效，响应携带更新后的 `ProfileData`；`persist_to_disk` 决定是否落盘；对称镜像由核心执行；全局层的 `override_enabled` 恒为开启，区域层与通道层传入 `override_enabled = false` 即移除该层 |
| 曲线预览 | `PreviewTransferCurve` | 对给定 `TuningLayer` 先按 §4.3 B 的参数范围截断，再在单极 $[0, 1]$ 或双极 $[-1, 1]$ 上等距采样死区、曲线、增益偏移与限幅后的静态传递曲线（不含 One-Euro）；`samples` 为 0 时取 64，其余截断到 2–512；返回 `TransferCurve { input, output }` |
| Avatar | `ListAvatarBindings`、`SetAvatarBinding` | `profile_id` 为空表示解除绑定并保留 `display_label`；`profile_id` 与 `display_label` 同时为空时删除该条目；`avatar_id` 为空返回 `BAD_REQUEST`，`profile_id` 指向不存在的预设返回 `NOT_FOUND`；删除预设时，指向它的绑定解除并保留标签；列表附带最近出现过的 Avatar ID，以及 `known_avatars`（§4.4 本地配置中的 Avatar：ID、名称与面部参数数，按最近出现顺序排列，未出现过的按配置修改时间排在后面） |
| 校准 | `CalibrateGazeZero`、`ResetGazeZero`、`PupilCalibration` | 零点校准要求原生眼动处于活跃状态，否则返回 `NATIVE_EYE_INACTIVE`；请求在采样开始时返回，采样结束、零点写入预设后推送 `PROFILE` 事件 |
| 设置 | `GetAppSettings`、`SaveAppSettings`、`GetOscDiagnostics` | 保存设置时同步开机自启与 OSC 配置；写注册表失败时设置已保存，返回 `AUTOSTART_FAILED` |
| 驱动 | `DriverAction`（`CHECK` / `INSTALL` / `UNINSTALL`） | 见 §4.8 |
| 遥测 | `SetTelemetrySubscription` | 每个连接单独订阅；`target_hz` 默认 60，范围 5–90 |
| 生命周期 | `ShutdownDaemon` | SteamVR 正通过代理连接且 `force = false` 时，返回 `STEAMVR_ACTIVE` |

- **推送事件**（`ServerEvent`）：
  - `TelemetryFrame`：只发给已订阅的连接，按订阅频率限频。内容包括：
    - 时间戳；
    - `raw_bs`（72 个原始通道，`include_raw_bs` 时提供）；
    - `raw_ue` / `tuned_ue`（按 `ChannelDescriptor.id` 索引，`include_ue` 时提供）；
    - `EyeTelemetry`：调参后的注视 $[-1, 1]$、原始瞳孔 mm、自适应区间、映射后的瞳孔 $[0, 1]$、睁眼度、冻结状态、硬件与实时 IPD（mm）；
    - 各路帧率。
  - `StateChangedEvent`：`StateChangeKind`（`STEAMVR`、`PICO_UDP`、`VRCHAT_AVATAR`、`PROFILE`、`DRIVER`、`TRACKING`、`WARNING`）、说明文字，以及最新的 `DaemonStatus`。
- **关键字段语义**：
  - `DaemonStatus.pico_udp_error` 非空，表示 UDP `29765` 无法绑定。
  - `DaemonStatus.current_avatar_name` 为当前 Avatar 在本地配置中的名称，查不到时为空。
  - `DaemonStatus.driven_channel_ids` 为当前发送计划实际驱动的 UE 通道 `id`，升序且不重复（§4.4）。
  - `TuningLayer.override_enabled` 对全局层无效。
  - `EyeTuningData.zero_*_offset_rad` 以弧度为单位。
  - `MatchedOscParamInfo.bit_width` 为 0 表示 Float 参数。

### 4.6 前端（`gui/`）

1. **隔离边界**：
   - 前端只依赖 `proto/ipc/adapter_ipc.proto`。`PicoFaceAdapter.Ipc` 在构建时由该文件生成 C# 类型，`PicoFaceAdapter.UI` 只引用这个程序集。
   - 前端不引用任何 Rust crate，不读写 `%APPDATA%\pico-face-adapter\` 下的文件，也不复算引擎数学；传递曲线由 `PreviewTransferCurve` 计算，参数范围由核心截断。
   - 用户主动选择的导入导出文件由前端读写，内容经 `ImportProfileJson` / `ExportProfileJson` 交给核心。
2. **进程与连接**：
   - 单实例：互斥体 `Local\PicoFaceAdapterUISingleInstance`；再次启动时激活已有窗口。
   - 启动后连接控制管道（每次尝试 400 ms 超时）。首次连接失败时拉起同目录的 `pico-daemon.exe`，并在 8 秒内保持“正在连接”状态；之后按 700 ms 间隔重连。
   - 连接后依次读取通道表、状态、设置、预设列表、Avatar 绑定与当前预设；此后每秒轮询 `GetDaemonStatus`，并响应 `StateChangedEvent`：
     - `PROFILE`：刷新预设列表与当前预设；
     - `VRCHAT_AVATAR`：刷新 Avatar 绑定；
     - `WARNING`：以通知条显示。
   - 遥测按需订阅：只有显示实时数据的页面可见、且窗口未最小化时，才以 60 Hz 订阅 `include_ue` 遥测；超过 500 ms 未更新的帧视为无数据。
3. **编辑提交**：
   - 滑块等连续调节以 `persist_to_disk = false` 实时发送，同一时刻只有一个请求在途，期间的修改合并为最新值；最后一次修改 400 ms 后再以 `persist_to_disk = true` 落盘。
   - 编辑期间不以核心回传的预设覆盖界面；提交结束后再与核心状态同步。
   - 设置页与输出页的修改先应用到界面，350 ms 后整体 `SaveAppSettings`，`default_profile_id` 取当前激活的预设；保存失败时重新读取设置。
4. **界面结构**（`NavigationView` + 自定义标题栏；标题栏中部为当前预设的下拉切换，右侧为无边框的追踪暂停按钮）：

| 页面 | 内容 |
| :--- | :--- |
| 概览 | 状态条：面捕、眼动 › 当前预设与运行状态 › VRChat，显示帧率、当前 Avatar 名称与参数数，缺少驱动时提供安装入口。面部卡按区域逐行显示实时电平；VRChat 已连接且已知当前 Avatar 时，行尾显示该区域被驱动的通道数 / 区域通道总数，部分驱动时数字为警示色，未驱动的区域电平以灰色显示；点击某行跳到面部页并选中该区域。眼动卡显示双眼注视、瞳孔、睁眼度与 IPD |
| 面部 | 左侧为全局 → 区域 → 通道树，行内显示独立层标记与实时电平；右侧为路径、独立层开关（开关旁显示与树中相同的独立层标记）、传递曲线（死区与限幅标记、实时点、区域下继承通道的点云）、通道轨迹与全部调参项；继承的数值以弱化样式显示，修改即生成独立层；页头“左右联动”开关开启时，通道标题旁显示对侧通道 |
| 眼动 | 校准零点（按钮内显示采样进度，完成后在眼位图上播放涟漪）与重置零点；双眼眼位、冻结状态与 IPD；注视、眼睑、瞳孔、眨眼冻结四组参数，控件随模式切换显示 |
| 预设 | 页头为导入与新建。VRChat 已连接时，顶部显示当前 Avatar（名称、参数数）及其绑定预设的下拉（含“—”表示不绑定）。预设列表每行为激活单选、名称、已绑定 Avatar 的标签（当前 Avatar 带绿色圆点，× 解除绑定）与添加按钮；添加弹层可搜索，依次列出当前 Avatar、有面部参数的 Avatar 与无面部参数的 Avatar（弱化显示），已绑定到本预设的打勾、绑定到其他预设的在右侧显示其预设名，点选即绑定或解绑。行尾菜单含重命名、复制、导出与删除，默认预设不可删除 |
| 输出 | VRChat 端点与自动发现、手动地址、当前 Avatar 名称；发送频率与实际频率、二进制参数与原生眼动开关、累计发送量；已匹配参数按地址前缀分组列出，同时存在 Float 与 Bool 时提供 全部 / Float / Bool 分段筛选，Bool 参数在行尾显示位宽与符号位；支持搜索 |
| 设置 | 开机启动、主题（跟随系统 / 浅色 / 深色）；SteamVR 驱动状态、安装 / 重新安装 / 卸载与路径；核心版本、运行时长与退出（SteamVR 使用中时二次确认后强制退出）；关于 |

5. **呈现原则**：
   - 界面不放说明文案。状态用圆点、颜色与数值表达，标签为带单位的短名词，滑块两端标出含义，控件随模式显隐，修改即时生效，没有保存按钮。错误码映射为简短的中文通知。
   - Avatar 一律以名称显示，依次取当前 Avatar 名称、`known_avatars` 中的名称、绑定标签，都没有时才用缩短的 ID。
   - 强调色只用于选中状态、主要操作与实时数据。
   - 页面内容区限宽（文档类页面 1000，面部与输出两栏页面 1240），卡片只有一层。
6. **主题**：`ui_theme` 为 `light`、`dark` 或其他值（跟随系统）；主题资源分浅色、深色与高对比度三套，窗口使用 Mica 背景。代码中创建的元素通过带 `ThemeResource` 的样式取色，以跟随窗口主题。

### 4.7 配置与日志

```text
%APPDATA%\pico-face-adapter\
├── settings.json            # 应用设置
├── avatar_bindings.json     # Avatar ID -> 预设 ID 映射，以及最近出现过的 Avatar
├── profiles\
│   ├── default.json         # 默认预设
│   └── <profile-id>.json    # 其他预设
└── logs\
    ├── daemon.log           # 启动时超过 2 MiB 则轮转
    └── daemon.log.old
```

- **`settings.json` 字段**：
  - `auto_start_on_login`（默认 `false`）
  - `osc_auto_discover`（默认 `true`）
  - `osc_manual_host` / `osc_manual_port`（默认 `127.0.0.1:9000`；端口越界时截断到 1–65535）
  - `osc_send_rate_hz`（默认 60）
  - `emit_vrc_native_eye_osc`（默认 `false`）
  - `osc_binary_bool_enabled`（默认 `true`）
  - `default_profile_id`（启动时激活的预设，由 `SetActiveProfile` 更新）
  - `ui_theme`（`light`、`dark`，其他值跟随系统）
  - 读取时忽略未知字段
- **预设文件**：包含三层调参、眼动参数与 `schema_version`。
- **写入方式**：所有 JSON 文件都先写临时文件，`fsync` 后原子替换。
- **损坏处理**：无法解析的文件改名为 `<文件名>.corrupt-<时间戳>` 保留，核心以默认值继续启动。

### 4.8 SteamVR 驱动管理（`pico-driver-mgr`）

- **驱动目录**：`%LOCALAPPDATA%\pico-face-adapter\steamvr-driver\pico_pipe_redirect\`，其中包括：
  - `driver.vrdrivermanifest`
  - `resources\settings\default.vrsettings`
  - `bin\win64\driver_pico_pipe_redirect.dll`
- **注册文件**：`%LOCALAPPDATA%\openvr\openvrpaths.vrpath` 的 `external_drivers` 列表。
- **安装**：
  - 首次安装前，把原文件备份为 `openvrpaths.vrpath.pico-adapter.bak`。
  - 移除列表中重复或过期的 `pico_pipe_redirect` 条目，把驱动目录插入列表首位，原子写回。
- **卸载**：移除所有 `pico_pipe_redirect` 条目并原子写回；列表为空时置为 `null`。
- **状态**：
  - 是否已注册；
  - DLL 是否存在；
  - 备份是否存在；
  - 驱动目录与注册文件的路径。

---

## 5. 构建

- **工具链**：
  - MSVC 工具链与 Windows 11 SDK；
  - Rust stable（`x86_64-pc-windows-msvc`）；
  - `protoc` 由 `protoc-bin-vendored` 随构建提供；
  - .NET 8 SDK（前端；Windows App SDK 与 `Grpc.Tools` 通过 NuGet 获取）。
- **构建命令**：`scripts\build.cmd`（或 `scripts\build.ps1 [-Configuration Debug|Release] [-SkipTests]`）依次执行：
  1. `cargo test --workspace --all-targets`；
  2. Rust 构建；
  3. 把 `pico-daemon.exe` 与 `driver_pico_pipe_redirect.dll` 汇总到 `dist\`；
  4. `dotnet publish` 前端（`win-x64`，依赖系统安装的 .NET 8 Desktop Runtime，Windows App SDK 随程序部署）到 `dist\`，只保留 `en-US`、`zh-CN`、`zh-TW` 资源目录。
- **前端单独构建**：在 `gui\PicoFaceAdapter.UI\` 下执行 `dotnet build`。
- **最低系统**：Windows 10 19041；推荐 Windows 11。
