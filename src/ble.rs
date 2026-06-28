//! BLE 配网服务（基于 trouBLE / trouble-host）。
//!
//! 暴露一个自定义 GATT 服务：手机写入 Wi-Fi 凭据并下发连接命令，
//! 设备通过 Status 特征实时把配网进度通知回手机。
//!
//! GATT 设计（128-bit UUID，基于 16-bit 别名 FF00~FF04）：
//! ```text
//! Service FF00
//!   ├─ FF01 SSID      (Write)        32 字节，0 填充，设备按首个 NUL 截断
//!   ├─ FF02 Password  (Write)        64 字节，0 填充
//!   ├─ FF03 Command   (Write)        1 字节：1 = 开始连接，2 = 清除/重配
//!   └─ FF04 Status    (Read/Notify)  1 字节状态码（见 ProvState：0~4）
//! ```
//!
//! 凭据采用「定长 0 填充」而非分包，故要求手机端先协商 MTU ≥ ~70
//! （安卓 `wx.setBLEMTU(247)`；iOS 自动协商到 ~185），即可单次写入。

use embassy_futures::join::join;
use embassy_futures::select::select;
use embassy_time::{Duration, Timer};
use esp_hal::peripherals::BT;
use esp_radio::ble::controller::BleConnector;
use esp_radio::Controller as RadioController;
use trouble_host::prelude::*;

use crate::state::{get_state, set_state, Credentials, ProvState, CREDENTIALS};

/// 最大并发连接数（配网只需 1 个）。
const CONNECTIONS_MAX: usize = 1;
/// L2CAP 信道数：信令 + ATT。
const L2CAP_CHANNELS_MAX: usize = 2;

/// 广播名 / 设备名。
const DEVICE_NAME: &str = "ESP32C6-PROV";

/// GATT 服务器定义。
#[gatt_server]
struct Server {
    prov: ProvService,
}

/// 配网服务：四个特征对应 SSID / 密码 / 命令 / 状态。
#[gatt_service(uuid = "0000FF00-0000-1000-8000-00805F9B34FB")]
struct ProvService {
    /// Wi-Fi 名称（32 字节，0 填充）
    #[characteristic(uuid = "0000FF01-0000-1000-8000-00805F9B34FB", write)]
    ssid: [u8; 32],
    /// Wi-Fi 密码（64 字节，0 填充）
    #[characteristic(uuid = "0000FF02-0000-1000-8000-00805F9B34FB", write, value = [0u8; 64])]
    password: [u8; 64],
    /// 命令：1 = 开始连接，2 = 清除/重配
    #[characteristic(uuid = "0000FF03-0000-1000-8000-00805F9B34FB", write)]
    command: u8,
    /// 状态码，设备主动 notify
    #[characteristic(uuid = "0000FF04-0000-1000-8000-00805F9B34FB", read, notify)]
    status: u8,
}

/// 运行 BLE 配网服务。在主任务内调用，永不返回。
pub async fn run(radio: &'static RadioController<'static>, bt: BT<'static>) -> ! {
    let connector = BleConnector::new(radio, bt, Default::default()).unwrap();
    let controller: ExternalController<_, 1> = ExternalController::new(connector);

    // 固定随机地址（量产可替换为芯片 MAC）。
    let address = Address::random([0xf0, 0xf5, 0xbd, 0x02, 0xdc, 0x3c]);
    let mut resources: HostResources<DefaultPacketPool, CONNECTIONS_MAX, L2CAP_CHANNELS_MAX> =
        HostResources::new();
    let stack = trouble_host::new(controller, &mut resources).set_random_address(address);
    let Host {
        mut peripheral,
        runner,
        ..
    } = stack.build();

    let server = Server::new_with_config(GapConfig::Peripheral(PeripheralConfig {
        name: DEVICE_NAME,
        appearance: &appearance::power_device::GENERIC_POWER_DEVICE,
    }))
    .unwrap();

    // ble_task 必须与广播/连接处理并行常驻运行。
    join(ble_task(runner), async {
        loop {
            set_state(ProvState::Advertising);
            esp_println::println!("[ble] 开始广播，设备名 {}", DEVICE_NAME);
            match advertise(DEVICE_NAME, &mut peripheral, &server).await {
                Ok(conn) => {
                    set_state(ProvState::BleConnected);
                    esp_println::println!("[ble] 手机已连接，等待写入凭据");
                    // 连接期间并行：处理 GATT 写事件 + 推送状态通知；任一结束即断开重广播。
                    let events = gatt_task(&server, &conn);
                    let notifier = status_notify_task(&server, &conn);
                    select(events, notifier).await;
                }
                Err(_) => Timer::after(Duration::from_secs(1)).await,
            }
        }
    })
    .await;

    // 上面的 join 永不返回，此处仅为满足 `-> !` 的类型要求。
    core::unreachable!()
}

/// BLE 主机后台任务：持续驱动协议栈。
async fn ble_task<C: Controller, P: PacketPool>(mut runner: Runner<'_, C, P>) {
    loop {
        if runner.run().await.is_err() {
            // 出错后短暂等待再继续，避免忙循环。
            Timer::after(Duration::from_millis(100)).await;
        }
    }
}

/// 构建广播数据并等待手机连接。
async fn advertise<'values, 'server, C: Controller>(
    name: &'values str,
    peripheral: &mut Peripheral<'values, C, DefaultPacketPool>,
    server: &'server Server<'values>,
) -> Result<GattConnection<'values, 'server, DefaultPacketPool>, BleHostError<C::Error>> {
    let mut adv_data = [0u8; 31];
    // 广播中带上服务 UUID（FF00，小端）+ 设备名，便于手机端按服务过滤。
    let len = AdStructure::encode_slice(
        &[
            AdStructure::Flags(LE_GENERAL_DISCOVERABLE | BR_EDR_NOT_SUPPORTED),
            AdStructure::ServiceUuids16(&[[0x00, 0xFF]]),
            AdStructure::CompleteLocalName(name.as_bytes()),
        ],
        &mut adv_data[..],
    )?;
    let advertiser = peripheral
        .advertise(
            &Default::default(),
            Advertisement::ConnectableScannableUndirected {
                adv_data: &adv_data[..len],
                scan_data: &[],
            },
        )
        .await?;
    let conn = advertiser.accept().await?.with_attribute_server(server)?;
    Ok(conn)
}

/// 处理 GATT 读写事件直到连接断开。
///
/// SSID / 密码写入由 trouble 自动存入特征值；当「命令」特征被写入 1 时，
/// 读取已存储的凭据并投递给 Wi-Fi 任务。
async fn gatt_task<P: PacketPool>(
    server: &Server<'_>,
    conn: &GattConnection<'_, '_, P>,
) -> Result<(), Error> {
    let cmd_handle = server.prov.command.handle;
    loop {
        match conn.next().await {
            GattConnectionEvent::Disconnected { .. } => break,
            GattConnectionEvent::Gatt { event } => {
                if let GattEvent::Write(ref w) = event {
                    if w.handle() == cmd_handle {
                        if let Some(&code) = w.data().first() {
                            handle_command(server, code);
                        }
                    }
                }
                // 必须 accept：写入会被存入特征值，同时把回复发回手机。
                if let Ok(reply) = event.accept() {
                    reply.send().await;
                }
            }
            _ => {}
        }
    }
    Ok(())
}

/// 处理命令特征写入。
fn handle_command(server: &Server<'_>, code: u8) {
    match code {
        // 1 = 开始连接：取出已写入的 SSID / 密码，构造凭据投递给 Wi-Fi 任务。
        1 => {
            let ssid_raw: [u8; 32] = server.get(&server.prov.ssid).unwrap_or([0; 32]);
            let pass_raw: [u8; 64] = server.get(&server.prov.password).unwrap_or([0; 64]);
            let creds = Credentials {
                ssid: trim_to_string(&ssid_raw),
                password: trim_to_string(&pass_raw),
            };
            // 安全考虑：只打印 SSID 与密码长度，不打印密码明文。
            esp_println::println!(
                "[ble] 收到凭据 ssid='{}' 密码长度={}，开始连接 Wi-Fi",
                creds.ssid.as_str(),
                creds.password.len()
            );
            set_state(ProvState::WifiConnecting);
            CREDENTIALS.signal(creds);
        }
        // 2 = 清除/重配：回到等待凭据状态。
        2 => set_state(ProvState::BleConnected),
        _ => {}
    }
}

/// 监视状态机，状态变化时通过 Status 特征 notify 手机。
async fn status_notify_task<P: PacketPool>(
    server: &Server<'_>,
    conn: &GattConnection<'_, '_, P>,
) -> Result<(), Error> {
    let mut last = u8::MAX;
    loop {
        let cur = get_state();
        if cur != last {
            last = cur;
            // 同步更新存储值（便于手机主动读取），再发送通知。
            let _ = server.set(&server.prov.status, &cur);
            if server.prov.status.notify(conn, &cur).await.is_err() {
                break;
            }
        }
        Timer::after(Duration::from_millis(100)).await;
    }
    Ok(())
}

/// 把定长 0 填充的字节数组按首个 NUL 截断并转为 UTF-8 字符串。
fn trim_to_string<const N: usize>(raw: &[u8]) -> heapless::String<N> {
    let end = raw.iter().position(|&b| b == 0).unwrap_or(raw.len());
    let mut s = heapless::String::new();
    if let Ok(text) = core::str::from_utf8(&raw[..end]) {
        let _ = s.push_str(text);
    }
    s
}
