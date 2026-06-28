//! 板载 WS2812 RGB 状态指示灯（GPIO8）。
//!
//! 单独的 embassy 任务，按 20ms 帧率读取全局状态机并渲染对应颜色/节奏，
//! 给用户即时的本地反馈，完全独立于 BLE/Wi-Fi 是否在线。
//!
//! 颜色编码（见 [`ProvState`]）：
//!   广播中 = 蓝慢呼吸 / 已连 BLE = 蓝常亮 / 连 Wi-Fi 中 = 黄快闪 /
//!   成功 = 绿呼吸 / 失败 = 红双闪

use embassy_time::{Duration, Timer};
use esp_hal::peripherals::{GPIO8, RMT};
use esp_hal::rmt::Rmt;
use esp_hal::time::Rate;
use esp_hal_smartled::{smart_led_buffer, SmartLedsAdapter};
use smart_leds::{SmartLedsWrite, RGB8};

use crate::state::{get_state, ProvState};

/// 刷新帧周期：20ms 足够平滑，CPU 占用可忽略。
const FRAME_MS: u64 = 20;
/// 熄灭色。
const OFF: RGB8 = RGB8 { r: 0, g: 0, b: 0 };

/// RGB 指示灯任务：拥有 RMT 与 GPIO8，自行构建 WS2812 驱动并永久运行。
#[embassy_executor::task]
pub async fn led_task(rmt: RMT<'static>, pin: GPIO8<'static>) {
    // 80MHz RMT 时钟驱动 WS2812 时序
    let rmt = Rmt::new(rmt, Rate::from_mhz(80)).unwrap();
    let mut buffer = smart_led_buffer!(1);
    let mut led = SmartLedsAdapter::new(rmt.channel0, pin, &mut buffer);

    let mut tick: u32 = 0;
    loop {
        let color = match get_state() {
            x if x == ProvState::Advertising as u8 => breathe(RGB8 { r: 0, g: 0, b: 24 }, tick, 50),
            x if x == ProvState::BleConnected as u8 => RGB8 { r: 0, g: 0, b: 24 },
            x if x == ProvState::WifiConnecting as u8 => blink(RGB8 { r: 20, g: 12, b: 0 }, tick, 10),
            x if x == ProvState::WifiConnected as u8 => breathe(RGB8 { r: 0, g: 24, b: 0 }, tick, 50),
            _ => double_blink(RGB8 { r: 24, g: 0, b: 0 }, tick),
        };
        let _ = led.write([color].iter().cloned());

        tick = tick.wrapping_add(1);
        Timer::after(Duration::from_millis(FRAME_MS)).await;
    }
}

/// 呼吸灯：亮度在 0..=base 之间三角波渐变，`half` 为半周期帧数。
fn breathe(base: RGB8, tick: u32, half: u32) -> RGB8 {
    let phase = tick % (half * 2);
    let level = if phase < half { phase } else { half * 2 - phase };
    scale(base, level, half)
}

/// 等间隔闪烁：亮 `half` 帧、灭 `half` 帧。
fn blink(base: RGB8, tick: u32, half: u32) -> RGB8 {
    if tick % (half * 2) < half {
        base
    } else {
        OFF
    }
}

/// 双闪：约 1.3s 周期内连闪两下后熄灭停顿。
fn double_blink(base: RGB8, tick: u32) -> RGB8 {
    match tick % 65 {
        0..=4 | 10..=14 => base,
        _ => OFF,
    }
}

/// 按 `num/den` 比例缩放颜色亮度。
fn scale(c: RGB8, num: u32, den: u32) -> RGB8 {
    RGB8 {
        r: (c.r as u32 * num / den) as u8,
        g: (c.g as u32 * num / den) as u8,
        b: (c.b as u32 * num / den) as u8,
    }
}
