//! Wi-Fi 连接子系统。
//!
//! 职责：
//!   1. 搭建 embassy-net 网络栈（DHCP 自动获取 IP）。
//!   2. 阻塞等待 BLE 模块投递的凭据（无凭据时任务零开销挂起）。
//!   3. 发起连接并等待拿到 IP，把结果写回全局状态机供 RGB / BLE 通知反映。

use embassy_executor::Spawner;
use embassy_net::{Runner, Stack, StackResources};
use embassy_time::{with_timeout, Duration, Timer};
use esp_hal::peripherals::WIFI;
use esp_hal::rng::Rng;
use esp_radio::wifi::{ClientConfig, ModeConfig, WifiController, WifiDevice};
use esp_radio::Controller;
use static_cell::StaticCell;

use crate::state::{set_state, ProvState, CREDENTIALS};

/// 「关联 + 拿到 IP」整体超时上限，超时即判失败（红灯），杜绝卡在连接中。
const ATTEMPT_TIMEOUT: Duration = Duration::from_secs(20);

/// 初始化网络栈并启动 Wi-Fi 相关任务。
pub fn start(spawner: Spawner, radio: &'static Controller<'static>, wifi: WIFI<'static>, rng: Rng) {
    let (controller, interfaces) =
        esp_radio::wifi::new(radio, wifi, Default::default()).unwrap();

    // 局域网主机名（DHCP Option 12，路由器客户端列表里显示）：esp32 + 3 位随机字符。
    let hostname = random_hostname(&rng);
    esp_println::println!("[wifi] 局域网主机名: {}", hostname.as_str());
    let mut dhcp_config = embassy_net::DhcpConfig::default();
    dhcp_config.hostname = Some(hostname);
    let config = embassy_net::Config::dhcpv4(dhcp_config);
    let seed = (rng.random() as u64) << 32 | rng.random() as u64;

    static RESOURCES: StaticCell<StackResources<3>> = StaticCell::new();
    let (stack, runner) = embassy_net::new(
        interfaces.sta,
        config,
        RESOURCES.init(StackResources::<3>::new()),
        seed,
    );

    spawner.must_spawn(net_task(runner));
    spawner.must_spawn(connection_task(controller, stack));
}

/// 生成主机名 `esp32` + 3 位随机字符（小写字母/数字）。长度 ≤ 32，符合 DHCP 主机名要求。
fn random_hostname(rng: &Rng) -> heapless::String<32> {
    const CHARS: &[u8] = b"abcdefghijklmnopqrstuvwxyz0123456789";
    let mut s: heapless::String<32> = heapless::String::new();
    let _ = s.push_str("esp32");
    for _ in 0..3 {
        let idx = (rng.random() as usize) % CHARS.len();
        let _ = s.push(CHARS[idx] as char);
    }
    s
}

/// embassy-net 后台任务：驱动协议栈收发与定时。
#[embassy_executor::task]
async fn net_task(mut runner: Runner<'static, WifiDevice<'static>>) {
    runner.run().await
}

/// 连接任务：等待凭据 → 配置并连接 → 等 DHCP IP → 更新状态。失败后回到等待，可重配。
#[embassy_executor::task]
async fn connection_task(mut controller: WifiController<'static>, stack: Stack<'static>) {
    loop {
        // 等待 BLE 投递凭据；期间任务挂起，不占 CPU。
        let creds = CREDENTIALS.wait().await;
        set_state(ProvState::WifiConnecting);

        // 干净重连：若上次已连上（重新配网场景），先断开旧连接。
        // 否则 connect_async 会因为收不到新的连接/断开事件而永久挂起（卡在黄灯）。
        if matches!(controller.is_connected(), Ok(true)) {
            esp_println::println!("[wifi] 重新配网，先断开旧连接");
            let _ = controller.disconnect_async().await;
        }

        let client = ModeConfig::Client(
            ClientConfig::default()
                .with_ssid(creds.ssid.as_str().into())
                .with_password(creds.password.as_str().into()),
        );
        if controller.set_config(&client).is_err() {
            set_state(ProvState::WifiFailed);
            continue;
        }

        // 首次连接前需启动 Wi-Fi 子系统。
        if !matches!(controller.is_started(), Ok(true)) {
            if controller.start_async().await.is_err() {
                set_state(ProvState::WifiFailed);
                continue;
            }
        }

        // 给「关联 + 拿到 IP」整体一个总超时：无论密码错、AP 不可达还是底层挂起，
        // 都会落到成功(绿)或失败(红)，绝不会卡在「连接中(黄灯)」。
        let connected = with_timeout(ATTEMPT_TIMEOUT, async {
            if controller.connect_async().await.is_err() {
                return false; // 关联失败（密码错 / 找不到 AP）
            }
            loop {
                if stack.config_v4().is_some() {
                    return true; // 已取得 IP
                }
                Timer::after(Duration::from_millis(200)).await;
            }
        })
        .await;

        if matches!(connected, Ok(true)) {
            esp_println::println!("[wifi] 连接成功，已取得 IP");
            set_state(ProvState::WifiConnected);
        } else {
            esp_println::println!("[wifi] 连接失败 / 超时");
            let _ = controller.disconnect_async().await; // 清理，便于下次重试
            set_state(ProvState::WifiFailed);
        }
    }
}
