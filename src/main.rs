#![no_std]
#![no_main]

//! ESP32-C6 BLE 配网固件入口。
//!
//! 整体架构（全异步，基于 embassy / esp-rtos）：
//! ```text
//!   state ── 全局状态机 + BLE→Wi-Fi 凭据通道（无锁，性能优先）
//!   led   ── 板载 WS2812 RGB 状态指示灯任务
//!   ble   ── BLE 广播 + GATT 配网服务（收 SSID/密码/命令，通知状态）
//!   wifi  ── 收到凭据后连接 Wi-Fi，回报连接结果
//! ```
//! 数据流：手机 ──BLE写──▶ ble ──Signal──▶ wifi ──连接──▶ 更新 state ──▶ led/ble 反馈

extern crate alloc;

mod ble;
mod led;
mod state;
mod wifi;

use embassy_executor::Spawner;
use esp_backtrace as _;
use esp_hal::clock::CpuClock;
use esp_hal::interrupt::software::SoftwareInterruptControl;
use esp_hal::rng::Rng;
use esp_hal::timer::timg::TimerGroup;
use esp_radio::Controller;

// 生成 ESP-IDF 格式 App Descriptor，供 bootloader 校验。
esp_bootloader_esp_idf::esp_app_desc!();

/// 把运行期初始化的值提升为 `'static`（embassy 任务要求参数 `'static`）。
macro_rules! mk_static {
    ($t:ty, $val:expr) => {{
        static STATIC_CELL: static_cell::StaticCell<$t> = static_cell::StaticCell::new();
        #[deny(unused_attributes)]
        let x = STATIC_CELL.uninit().write(($val));
        x
    }};
}

#[esp_rtos::main]
async fn main(spawner: Spawner) -> ! {
    // ---- 1. 基础硬件与日志 ----
    esp_println::logger::init_logger_from_env();
    let peripherals = esp_hal::init(esp_hal::Config::default().with_cpu_clock(CpuClock::max()));

    // 无线协议栈（Wi-Fi/BLE/coex）+ trouble 需要堆。
    esp_alloc::heap_allocator!(size: 110 * 1024);

    // ---- 2. 启动 esp-rtos 调度器（embassy 执行器运行其上）----
    let timg0 = TimerGroup::new(peripherals.TIMG0);
    let sw_int = SoftwareInterruptControl::new(peripherals.SW_INTERRUPT);
    esp_rtos::start(timg0.timer0, sw_int.software_interrupt0);

    // ---- 3. 初始化共享无线控制器（Wi-Fi 与 BLE 共用，coex 共存）----
    let radio = &*mk_static!(Controller<'static>, esp_radio::init().unwrap());
    esp_println::println!("[init] 无线控制器就绪，启动 LED / Wi-Fi / BLE 任务");

    // ---- 4. RGB 指示灯任务（板载 WS2812 @ GPIO8）----
    spawner.must_spawn(led::led_task(peripherals.RMT, peripherals.GPIO8));

    // ---- 5. Wi-Fi 子系统（网络栈 + 连接任务，等待 BLE 投递凭据）----
    wifi::start(spawner, radio, peripherals.WIFI, Rng::new());

    // ---- 6. 在主任务内运行 BLE 配网服务（永不返回）----
    ble::run(radio, peripherals.BT).await
}
