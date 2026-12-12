# PICO Connect 本地通信协议

适用版本：PICO Connect v20.6.7+（`PICO Streaming Service.exe` v2.5.6.7）。

---

## 1. 本地通信拓扑

PICO Connect 在 PC 端由三部分组成：**Electron 前端**、**核心服务 `PICO Streaming Service.exe`**，以及 **VR Runtime 驱动**（SteamVR 与 OpenXR 二选一）。面捕与眼动走**两条相互独立的本地通道**：

```mermaid
flowchart LR
    HMD["PICO 头显\n(PICO Connect App)"] <-->|"Wi-Fi / USB 串流会话\n(Protobuf 事件)"| SVC["PICO Streaming Service.exe"]

    UI["PICO Connect Electron UI"] <-->|"控制/配置 IPC"| SVC

    subgraph DriverSlot["Windows Named Pipe: pico_connect_pipe (单 driver_client_ 槽位互斥)"]
        SVC <-->|"5B 帧头 + ps_rpc + EventMessage\n(位姿 / 手追 / 原生眼动与瞳孔)"| SVR["SteamVR: driver_pico.dll\n(ps_steamvr_driver_sdk.dll)"]
        SVC <-.->|"同协议栈, 与 SteamVR 互斥"| OXR["OpenXR: picostreaming-openxr.dll\n(ps_openxr_sdk.dll)"]
    end

    subgraph FaceUDP["UDP 面捕通道 (FacialDataAdapter, 源端口 127.0.0.1:29866)"]
        SVC -->|"Mode 0: OSC Bundle\n127.0.0.1:9000"| VRC["OSC 接收端 (如 VRChat)"]
        SVC -->|"Mode 1: 896B PxrFTInfo\n127.0.0.1:29763"| LEG["Legacy 二进制接收端"]
        SVC -->|"Mode 2: 912B Header+PxrFTInfo\n127.0.0.1:29765"| VRCFT["Mode 2 二进制接收端"]
    end
```

### 本地端点

| 通道 | 传输层 | 本地源端口 | 本地目标端点 | 方向 | 承载数据 |
| :--- | :--- | :--- | :--- | :--- | :--- |
| **面捕（OSC）** | UDP | `127.0.0.1:29866` | `127.0.0.1:9000` | 服务 → 接收端 | OSC Bundle（52 或 72 条 `/avatar/parameters/*`） |
| **面捕（Mode 1）** | UDP | `127.0.0.1:29866` | `127.0.0.1:29763` | 服务 → 接收端 | 896B 裸 `PxrFTInfo` |
| **面捕（Mode 2）** | UDP | `127.0.0.1:29866` | `127.0.0.1:29765` | 服务 → 接收端 | 912B（16B `TrackingDataHeader` + 896B `PxrFTInfo`） |
| **驱动 / XR 主通道** | Windows Named Pipe | — | `\\.\pipe\pico_connect_pipe` | 双向 | `ps_base` 5B 帧头 + `ps_rpc` + `EventMessage`（位姿、IPD、手追、原生眼动与瞳孔） |

- Windows 上，主通道只走命名管道 `\\.\pipe\pico_connect_pipe`，不使用 TCP。Electron 前端也连接这条管道，但不占用驱动槽位。
- **单槽位互斥**：服务端只维护**一个** `driver_client_` 槽位，SteamVR 驱动与 OpenXR Runtime 共用。槽位被占用时，第二个驱动客户端会经历以下过程（已连接的客户端不受影响）：
  1. 服务端先返回 `ConnectToServiceResp(Success)`；
  2. 随后记录 `"driver client existed, refuse this client"`；
  3. 下发 `kRequest`（`cmd_id = 3001`，`DisconnectClientReq`）；
  4. 断开管道。

---

## 2. 面捕 UDP 协议（`FacialDataAdapter`）

无论使用哪个 Runtime，头显上报的 `ps_rpc.FacialSimulationDataEvent` 都由服务端的 `FacialDataAdapter` 统一经 UDP 发出。

### 2.1 设置项与协议模式

PICO Connect 面部追踪下拉框的选项映射到 `faceTrackingMode` 与 `faceTrackingTransferProtocol`（即服务端的 `adapter_mode`）：

| 选项 ID | 名称 | `faceTrackingMode` | `faceTrackingTransferProtocol` | 输出端点与格式 |
| :---: | :--- | :---: | :---: | :--- |
| `0` | 关闭 / Off | `0` | `0` | 无 |
| `1` | 面部追踪 / Face Only | `1` | `0` | UDP `127.0.0.1:9000`，OSC Bundle（52 通道） |
| `4` | 混合模式 / Hybrid | `4` | `0` | UDP `127.0.0.1:9000`，OSC Bundle（72 通道） |
| `3` | 混合VRCFT模式 / VRCFT | `1` | `2` | **UDP `127.0.0.1:29765`，912B 二进制包** |

`adapter_mode = 1`（目标 `127.0.0.1:29763`，896B 无包头的 `PxrFTInfo`）没有对应的界面选项。

### 2.2 Mode 2（`127.0.0.1:29765`）912 字节帧

小端序，定长 **912 字节（`0x390`）**，频率 90 Hz：

```c
// 偏移 0x000 .. 0x00F (16 bytes)
struct TrackingDataHeader {
    uint16_t magic;        // 0x00: 固定 0x3300 (小端字节流: 00 33)
    uint8_t  version;      // 0x02: 固定 0x02
    uint8_t  sim_mode;     // 0x03: 面部仿真模式 (facial_simulation_mode)
    uint32_t flags;        // 0x04: 固定 0x00010100 (小端字节流: 00 01 01 00)
    int64_t  timestamp_ns; // 0x08: 纳秒时间戳，与 PxrFTInfo.timestamp_ns 相同
};

// 偏移 0x010 .. 0x38F (896 bytes / 0x380)
struct PxrFTInfo {
    int64_t  timestamp_ns;          // 0x010: 纳秒时间戳
    float    blendShapeWeight[72];  // 0x018 .. 0x137: 72 个 float32 权重 (288 bytes)
    uint8_t  reserved[600];         // 0x138 .. 0x38F: 保留区，全 0
};
```

Mode 1（`127.0.0.1:29763`）直接发送上面 896 字节的 `PxrFTInfo`，不带 16 字节的 `TrackingDataHeader`。

### 2.3 Mode 0（`127.0.0.1:9000`）OSC 格式

每帧是一个 **OSC Bundle**（`#bundle\0` + 8B timetag），内含 52 条（FT 模式，索引 `0..51`）或 72 条（混合模式，索引 `0..71`）OSC Message：
- Address：`/avatar/parameters/<BlendshapeName>`（见下表）
- Type Tag：`,f`（单个 IEEE-754 `float32`，大端序）

### 2.4 0..71 通道索引

`0..51` 为 52 个 ARKit/PICO 面部 Blendshape，`52..71` 为 20 个音频口型 Viseme：

| Index | 名称 | 分类 | Index | 名称 | 分类 |
| :---: | :--- | :--- | :---: | :--- | :--- |
| `0` | `EyeLookDown_L` | 眼部 | `36` | `BrowOuterUp_R` | 眉毛 |
| `1` | `NoseSneer_L` | 鼻部 | `37` | `CheekSquint_R` | 脸颊 |
| `2` | `EyeLookIn_L` | 眼部 | `38` | `EyeBlink_R` | 眼部 |
| `3` | `BrowInnerUp` | 眉毛 | `39` | `MouthUpperUp_L` | 嘴部 |
| `4` | `BrowDown_R` | 眉毛 | `40` | `MouthFrown_R` | 嘴部 |
| `5` | `MouthClose` | 嘴部 | `41` | `EyeSquint_R` | 眼部 |
| `6` | `MouthLowerDown_R` | 嘴部 | `42` | `MouthStretch_R` | 嘴部 |
| `7` | `JawOpen` | 下颌 | `43` | `CheekPuff` | 脸颊 |
| `8` | `MouthUpperUp_R` | 嘴部 | `44` | `EyeLookOut_L` | 眼部 |
| `9` | `MouthShrugUpper` | 嘴部 | `45` | `EyeLookOut_R` | 眼部 |
| `10` | `MouthFunnel` | 嘴部 | `46` | `EyeWide_R` | 眼部 |
| `11` | `EyeLookIn_R` | 眼部 | `47` | `EyeWide_L` | 眼部 |
| `12` | `EyeLookDown_R` | 眼部 | `48` | `MouthRight` | 嘴部 |
| `13` | `NoseSneer_R` | 鼻部 | `49` | `MouthDimple_L` | 嘴部 |
| `14` | `MouthRollUpper` | 嘴部 | `50` | `MouthLowerDown_L` | 嘴部 |
| `15` | `JawRight` | 下颌 | `51` | `TongueOut` | 舌头 |
| `16` | `BrowDown_L` | 眉毛 | `52` | `PP` | Viseme |
| `17` | `MouthShrugLower` | 嘴部 | `53` | `CH` | Viseme |
| `18` | `MouthRollLower` | 嘴部 | `54` | `o` | Viseme |
| `19` | `MouthSmile_L` | 嘴部 | `55` | `O` | Viseme |
| `20` | `MouthPress_L` | 嘴部 | `56` | `I` | Viseme |
| `21` | `MouthSmile_R` | 嘴部 | `57` | `u` | Viseme |
| `22` | `MouthPress_R` | 嘴部 | `58` | `RR` | Viseme |
| `23` | `MouthDimple_R` | 嘴部 | `59` | `XX` | Viseme |
| `24` | `MouthLeft` | 嘴部 | `60` | `aa` | Viseme |
| `25` | `JawForward` | 下颌 | `61` | `i` | Viseme |
| `26` | `EyeSquint_L` | 眼部 | `62` | `FF` | Viseme |
| `27` | `MouthFrown_L` | 嘴部 | `63` | `U` | Viseme |
| `28` | `EyeBlink_L` | 眼部 | `64` | `TH` | Viseme |
| `29` | `CheekSquint_L` | 脸颊 | `65` | `kk` | Viseme |
| `30` | `BrowOuterUp_L` | 眉毛 | `66` | `SS` | Viseme |
| `31` | `EyeLookUp_L` | 眼部 | `67` | `e` | Viseme |
| `32` | `JawLeft` | 下颌 | `68` | `DD` | Viseme |
| `33` | `MouthStretch_L` | 嘴部 | `69` | `E` | Viseme |
| `34` | `MouthPucker` | 嘴部 | `70` | `nn` | Viseme |
| `35` | `EyeLookUp_R` | 眼部 | `71` | `sil` | Viseme |

---

## 3. 主通道协议（`\\.\pipe\pico_connect_pipe`）

Electron 前端、SteamVR 驱动（`ps_steamvr_driver_sdk.dll`）与 OpenXR Runtime（`ps_openxr_sdk.dll`）都通过命名管道 `\\.\pipe\pico_connect_pipe` 与 `PICO Streaming Service.exe` 通信，使用同一套 `ps_base` 传输层与 `ps_rpc` 协议栈。管道两端都启用了 `packet_flag = 1, channel_flag = 1`，所以线上帧格式与 `ps_base::PacketParser` 一致。

### 3.1 分层帧结构（L4 → L6）

```
+-------------------------------------------------------------------------+
| L4: ps_base::PacketParser (5 bytes header)                              |
|   [0]      uint8_t  channel      = 0x00 (恒定 0)                        |
|   [1..4]   uint32_t payload_len  = Big-Endian (htonl/ntohl), 不含5B头   |
+-------------------------------------------------------------------------+
| L5: ps_rpc::Rpc (payload_len bytes)                                     |
|   高 4 bit = MessageType:                                               |
|     1 (kRaw)      : [0x10] + raw bytes                                  |
|     2 (kNotify)   : uint16_be(0x2000 | (cmd_id & 0x0FFF)) + body        |
|     3 (kRequest)  : [0x30] + pb::ps_rpc.Request                         |
|     4 (kResponse) : [0x40] + pb::ps_rpc.Response                        |
+-------------------------------------------------------------------------+
| L6: Protobuf 载荷                                                       |
|   对于事件通知 (kNotify, cmd_id = 2003 / 0x07D3 -> 字节 0x27 0xD3):      |
|     body = pb::ps_rpc.EventMessage { event_id, event_type, contents }   |
+-------------------------------------------------------------------------+
```

#### L4 规则
- `channel`：本地管道上恒为 `0x00`。
- `payload_len`：大端序，**只计 L5 + L6 的长度，不含 5 字节头**；合法范围 `1 .. 0x2000000`（32 MiB），超出范围即为错误帧。

#### L5 `cmd_id`

| `MessageType` | `cmd_id` | 十六进制 | 用途 | 载荷类型 |
| :--- | :---: | :---: | :--- | :--- |
| `kRequest` (`3`) | `1001` | `0x03E9` | `ConnectToService` | `ps_rpc.ConnectToServiceReq` / `Resp` |
| `kRequest` (`3`) | `1002` | `0x03EA` | `DisconnectFromService` | `ps_rpc.DisconnectFromServiceReq` / `Resp` |
| `kRequest` (`3`) | `2001` | `0x07D1` | `ProcessClientRequest` | `ps_rpc.EventMessage` |
| `kNotify` (`2`) | `2003` | `0x07D3` | `ProcessNotifyEvent`（双向事件流） | `ps_rpc.EventMessage` |
| `kRequest` (`3`) | `3001` | `0x0BB9` | `DisconnectClient`（服务端主动断开） | `ps_rpc.DisconnectClientReq` / `Resp` |

#### L6 事件封装（`ps_rpc.EventMessage`）
- `event_id`（field 1，`int32`）：默认 `0`，proto3 编码时可省略。
- `event_type`（field 2，`bytes`）：事件 Protobuf 的**短名称 `Descriptor::name()`，不带 `"ps_rpc."` 包前缀**，例如 `"ChangeEyeTrackingStateEvent"`、`"EyeTrackingDataEvent"`、`"DevicePoseEvent"`。带前缀的名称不会被服务端识别。
- `contents`（field 3，`bytes`）：事件 Protobuf 的序列化字节。

`ps_rpc` 的 `.proto` 定义位于 [`docs/proto/`](./proto/)。

### 3.2 帧示例：开启原生眼动

`ChangeEyeTrackingStateEvent { enable_flag: true }`，总长 **40 字节**：

```text
[L4 5B]  00 00 00 00 23                       // channel=0, payload_len=35 (0x23)
[L5 2B]  27 d3                                // kNotify(2) | cmd_id=2003 (0x07D3)
[L6 33B] 12 1b                                // EventMessage.event_type (field 2, len=27)
         43 68 61 6e 67 65 45 79 65 54 72 61  // "ChangeEyeTra"
         63 6b 69 6e 67 53 74 61 74 65 45 76  // "ckingStateEv"
         65 6e 74                             // "ent"
         1a 02                                // EventMessage.contents (field 3, len=2)
         08 01                                // ChangeEyeTrackingStateEvent.enable_flag = true
```

---

## 4. 原生眼动与瞳孔事件

字段定义见 [`docs/proto/ps_rpc/streaming/eye_tracking.proto`](./proto/ps_rpc/streaming/eye_tracking.proto)。

### 4.1 开关与推送

- **开关事件**：`event_type = "ChangeEyeTrackingStateEvent"`。
  - `enable_flag = true`（`0x08 0x01`）：头显开始全量原生眼动上报（`et_khr` + `et_pico` + `gaze_data`）。
  - `enable_flag = false`（`0x08 0x00`）：头显停止全量上报。
- **推送模型**：
  - 开启后，头显持续主动推送 `EyeTrackingDataEvent`，无需轮询。
  - 未开启时，SteamVR 会话中仍以 90 Hz 推送只含 `gaze_data` 的精简帧（`et_khr_available = false`、`et_pico_available = false`）。
- **服务端转发规则**：
  - **上行**：`"ChangeEyeTrackingStateEvent"` 在服务端白名单中。无论当前驱动客户端是 SteamVR 还是 OpenXR，服务端都会以可靠传输将其转发给头显。
  - **下行**：`"EyeTrackingDataEvent"` 也在转发白名单中。只要有驱动客户端连接，服务端就把它推给当前的 `driver_client_`，包括 SteamVR 驱动。
- **SteamVR 驱动边界**：`ps_steamvr_driver_sdk.dll` 只处理 25 种事件（位姿、手柄、手追、全身动捕、FOV/IPD、帧同步等），**不识别 `EyeTrackingDataEvent`**，收到时会记录 `"undefined event_type: "`。因此，在 `\\.\pipe\pico_connect_pipe` 上截获 `EyeTrackingDataEvent` 的代理必须把它从发往 `driver_pico.dll` 的数据中剥离。

### 4.2 `EyeTrackingDataEvent`

字段号**不连续**：

| Field # | 字段名 | 类型 | 说明 |
| :---: | :--- | :--- | :--- |
| `1` | `timestamp_ns` | `int64` | 纳秒时间戳 |
| `1001` | `et_khr_available` | `bool` | `et_khr` 是否有效 |
| `1002` | `et_khr` | `EyeTrackingDataKHR` | 世界/舞台空间的组合视线位姿（`position` + `rotation` 四元数，**右手系**，对应 `XrPosef`） |
| `2001` | `et_pico_available` | `bool` | `et_pico` 是否有效 |
| `2003` | `et_pico` | `EyeTrackingDataPICO` | PICO 原生全量眼动（左右眼独立 + 瞳孔 + 睁眼度） |
| `2004` | `gaze_data` | `EyeGazeData2D` | 2D 视线坐标 `(left_x, left_y, right_x, right_y)`；左右眼 X 坐标各带约 `+0.20 / -0.20` 的光学中心偏置 |

### 4.3 `EyeTrackingDataPICO`

| 字段 | Field # | 单位 / 取值 | 语义 |
| :--- | :---: | :--- | :--- |
| `left/right/combined_eye_pose_status` | `1, 2, 3` | 位掩码（`int32`） | **非 `0` 即有效**；闭眼或丢失追踪时为 `0` |
| `left/right/combined_eye_gaze_position` | `4, 5, 6` | 米（m） | 眼球中心位置，**右手系**（`+X` 右、`+Y` 上、`-Z` 前）；左右眼位置差即眼球中心距。消费端可按距离量级（> 1 视为毫米）兼容毫米制数据 |
| `left/right/combined_eye_gaze_vector` | `7, 8, 9` | 单位向量 | **单位化右手系**视线方向（`+X` 右、`+Y` 上、`-Z` 前）；闭眼或丢失追踪时为 `(0, 0, 0)` |
| `left/right_eye_openness` | `10, 11` | `0.0 ~ 1.0` | 睁眼度，`1.0` 为完全睁开 |
| `left/right_eye_pupil_dilation` | `12, 13` | 毫米（mm） | 瞳孔直径；闭眼或丢失追踪时为 `0`，消费端须以 `pose_status != 0 && pupil > 0` 判定有效 |
| `left/right_inner_eye_corner_position` | `14, 15` | 2D UV `(x, y)` | v20.6.7 中恒为 `(0, 0)` |
| `foveated_gaze_direction` / `state` | `16, 17` | 单位向量 / 状态 | 注视点渲染方向，等于 `(-C.x, C.y, -C.z)`（`C` 为组合视线向量，**`+Z` 前**） |
| `left/right_eye_pupil_position` | `18, 19` | 归一化 `[0, 1]` | 瞳孔在眼图中的位置；`eye_image_width (20)` / `eye_image_height (21)` 在 v20.6.7 中为 `0` |

### 4.4 瞳距（IPD）

- **硬件 IPD**：主管道事件 `IpdChangedEvent`。头显调节瞳距时主动推送，单位为米。左右眼偏移另由 `ViewLocationsEvent` 推送。
- **实时眼球中心距**：每帧 `right_eye_gaze_position - left_eye_gaze_position` 的 3D 欧氏距离，频率 90 Hz。

---

## 5. 命名管道接入与重定向

1. **管道参数与客户端 API**：
   - 服务端（`ps_base.dll` `TransportServerNamedPipe`）创建 `\\.\pipe\pico_connect_pipe` 时使用：
     - `PIPE_ACCESS_DUPLEX | FILE_FLAG_OVERLAPPED`；
     - `PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT`；
     - 2 MiB 收发缓冲区。
   - 客户端（`ps_base.dll` `TransportClientNamedPipe::Start`）通过 ANSI 版 **`KERNEL32.dll!CreateFileA`**（`FILE_FLAG_OVERLAPPED`）打开管道。因此重定向要拦截 `ps_base.dll` 的 `CreateFileA`，`CreateFileW` 一并拦截。
2. **SteamVR 驱动加载顺序**：
   - `driver_pico.dll` 声明 `"redirectsDisplay": true`，属于 SteamVR Phase 1 HMD 候选驱动。
   - 在 `vrserver.exe` 内安装 IAT Hook 的辅助驱动须满足：
     - 在 `driver.vrdrivermanifest` 中同样声明 `"redirectsDisplay": true` 与 `"hmd_presence": ["*.*"]`；
     - 在 `resources/settings/default.vrsettings` 中设置高于 `VirtualDesktop`（`1000`）与 `pico`（`0`）的 `"loadPriority"`；
     - 在 `DllMain` 中以 `GET_MODULE_HANDLE_EX_FLAG_PIN` 锁定模块，并注册 `LdrRegisterDllNotification`。
   - `Init()` 返回 `VRInitError_Init_HmdNotFound (108)` 后，SteamVR 继续加载 `driver_pico.dll`，`ps_base.dll` 载入时 Hook 即生效。
3. **帧边界透传与事件剥离**：
   - 代理按 L4 帧边界双向转发数据。
   - 收到 `DevicePoseEvent` 后，向服务端注入 40 字节的 `ChangeEyeTrackingStateEvent { enable_flag: true }`。
   - 截获下行的 `EyeTrackingDataEvent` 并剥离，不转发给 `driver_pico.dll`。
