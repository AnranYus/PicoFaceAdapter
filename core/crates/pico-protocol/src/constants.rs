pub const PICO_CONNECT_PIPE: &str = r"\\.\pipe\pico_connect_pipe";
pub const PICO_PROXY_PIPE: &str = r"\\.\pipe\pico_connect_pipe_proxy";
pub const ADAPTER_CTL_PIPE: &str = r"\\.\pipe\pico_face_adapter_ctl";

pub const PICO_PIPE_BUFFER_BYTES: u32 = 2 * 1024 * 1024;

pub const UDP_FACE_BIND_ADDR: &str = "127.0.0.1:29765";
pub const UDP_FACE_PACKET_LEN: usize = 912;
pub const UDP_FACE_LEGACY_LEN: usize = 896;
pub const UDP_FACE_HEADER_LEN: usize = 16;
pub const UDP_FACE_MAGIC: u16 = 0x3300;
pub const UDP_FACE_VERSION: u8 = 0x02;
pub const UDP_FACE_DEFAULT_FLAGS: u32 = 0x0001_0100;
pub const PICO_CHANNEL_COUNT: usize = 72;
pub const PICO_BLENDSHAPE_COUNT: usize = 52;

pub const PIPE_HEADER_LEN: usize = 5;
pub const MAX_PIPE_PAYLOAD_LEN: usize = 0x0200_0000;
pub const MSG_TYPE_RAW: u8 = 1;
pub const MSG_TYPE_NOTIFY: u8 = 2;
pub const MSG_TYPE_REQUEST: u8 = 3;
pub const MSG_TYPE_RESPONSE: u8 = 4;

pub const CMD_NOTIFY_EVENT: u16 = 2003;
pub const NOTIFY_EVENT_PREFIX: [u8; 2] = [0x27, 0xD3];

pub const EVENT_CHANGE_EYE_TRACKING_STATE: &str = "ChangeEyeTrackingStateEvent";
pub const EVENT_EYE_TRACKING_DATA: &str = "EyeTrackingDataEvent";
pub const EVENT_DEVICE_POSE: &str = "DevicePoseEvent";
pub const EVENT_IPD_CHANGED: &str = "IpdChangedEvent";
pub const EVENT_VIEW_LOCATIONS: &str = "ViewLocationsEvent";
