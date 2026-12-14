#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum DeviceKind {
    Other,
    Mouse,
    Headset,
    Keyboard,
    Gamepad,
}

#[derive(Clone, Debug)]
pub struct DeviceStatus {
    pub key: String,
    pub name: String,
    pub via: String,
    pub kind: DeviceKind,
    pub percent: i32, // 0..100, or -1 when unknown
    pub level_text: String,
    pub charging: bool,
    pub asleep: bool,
    pub connected: bool,
    pub millivolts: i32,
    pub grace_sec: i32,
}

impl Default for DeviceStatus {
    fn default() -> Self {
        Self {
            key: String::new(),
            name: String::new(),
            via: String::new(),
            kind: DeviceKind::Other,
            percent: -1,
            level_text: String::new(),
            charging: false,
            asleep: false,
            connected: true,
            millivolts: 0,
            grace_sec: 0,
        }
    }
}

#[derive(Clone, Debug)]
pub struct WidgetItem {
    pub kind: DeviceKind,
    pub percent: i32,
    pub text: String,
    pub charging: bool,
    pub dim: bool,
    pub low: bool,
    pub bluetooth: bool,
}
