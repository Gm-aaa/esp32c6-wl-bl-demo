//! 全局共享状态。
//!
//! 性能优先：当前状态用无锁原子量（任意任务零成本读写）；
//! BLE → Wi-Fi 的凭据用 embassy `Signal` 一次性投递，避免互斥锁与轮询开销。
//!
//! 状态码同时驱动两路反馈：板载 RGB 灯（[`crate::led`]）与 BLE Status 通知（[`crate::ble`]）。

use core::sync::atomic::{AtomicU8, Ordering};

use embassy_sync::blocking_mutex::raw::CriticalSectionRawMutex;
use embassy_sync::signal::Signal;
use heapless::String;

/// 配网状态机。判别值即 BLE `Status` 特征上报给手机的状态码。
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum ProvState {
    /// 0：BLE 广播中，等待手机连接（RGB 蓝色慢呼吸）
    Advertising = 0,
    /// 1：手机已连接 BLE，等待写入凭据（RGB 蓝色常亮）
    BleConnected = 1,
    /// 2：已收到凭据，正在连接 Wi-Fi（RGB 黄色快闪）
    WifiConnecting = 2,
    /// 3：Wi-Fi 连接成功并取得 IP（RGB 绿色呼吸）
    WifiConnected = 3,
    /// 4：Wi-Fi 连接失败 / 超时（RGB 红色双闪）
    WifiFailed = 4,
}

/// 当前配网状态，初始为「广播中」。
static STATE: AtomicU8 = AtomicU8::new(ProvState::Advertising as u8);

/// 更新当前状态（任意任务可调用）。
#[inline]
pub fn set_state(s: ProvState) {
    STATE.store(s as u8, Ordering::Relaxed);
}

/// 读取当前状态码（0~4）。
#[inline]
pub fn get_state() -> u8 {
    STATE.load(Ordering::Relaxed)
}

/// Wi-Fi 凭据。长度上限遵循 802.11：SSID ≤ 32 字节，PSK ≤ 63 字节。
#[derive(Clone)]
pub struct Credentials {
    pub ssid: String<32>,
    pub password: String<64>,
}

/// BLE 模块收齐凭据后，通过该 Signal 一次性投递给 Wi-Fi 连接任务。
pub static CREDENTIALS: Signal<CriticalSectionRawMutex, Credentials> = Signal::new();
