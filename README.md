# esp32c6-wl-bl-demo

ESP32-C6 蓝牙配网（Wi-Fi + BLE）。一个智能家居节点的最小可用方案：**用手机蓝牙给 ESP32-C6 下发 Wi-Fi 凭据完成联网**，板载 RGB 灯用状态机实时显示配网进度。

- **固件**：Rust（`no_std` + Embassy 异步 + esp-hal 1.0），跑在 ESP32-C6-DevKitC-1 上。
- **前端**：微信小程序（iOS / 安卓通用），通过 BLE GATT 写入凭据、订阅状态。
- **状态**：✅ 已在安卓端端到端验证（BLE 配对 → 写凭据 → 连上 Wi-Fi）。

为什么是这套组合：ESP32-C6 同时有 Wi-Fi 6 / BLE 5 / 802.15.4，BLE 配网体验优于 SoftAP；微信小程序免安装、扫码即用，且 BLE 能力 iOS/安卓都支持（Web Bluetooth 在 iOS 上不可用）。

---

## 目录结构

```
esp32-c6.dev/
├── src/                      固件源码（分模块）
│   ├── main.rs               入口：初始化 + 拉起 LED/Wi-Fi/BLE 任务
│   ├── state.rs              全局状态机 + BLE→Wi-Fi 凭据通道（无锁）
│   ├── led.rs                板载 WS2812 RGB 状态指示灯任务
│   ├── ble.rs                BLE 广播 + GATT 配网服务
│   └── wifi.rs               收到凭据后连接 Wi-Fi，回报结果
├── Cargo.toml                依赖（esp-radio 0.17 + esp-rtos 0.2 + trouble-host 0.5）
├── miniprogram-prov/         微信小程序（见其内 README）
└── README.md                 本文件
```

---

## RGB 状态机（核心）

板载 WS2812（GPIO8）用 5 个状态反映配网全过程，状态码同时通过 BLE `Status` 特征（FF04）通知手机，小程序界面颜色与板子同步。

### 状态转移图

```
                    上电
                     │
                     ▼
            ┌───────────────────┐   手机建立 BLE 连接   ┌───────────────────┐
            │ 0  Advertising    │ ───────────────────▶ │ 1  BleConnected   │
            │    蓝色慢呼吸      │ ◀─────────────────── │    蓝色常亮        │
            └───────────────────┘     BLE 断开/重广播    └─────────┬─────────┘
                     ▲                                            │ 收到凭据 (CMD=1)
                     │ BLE 断开                                    ▼
                     │                                  ┌───────────────────┐
                     │                                  │ 2  WifiConnecting │
                     │                                  │    黄色快闪        │
                     │                                  └────┬─────────┬────┘
                     │                            连接成功    │         │  密码错/超时
                     │                                       ▼         ▼
                     │                       ┌───────────────────┐ ┌───────────────────┐
                     └────────── 重配 ────────│ 3  WifiConnected  │ │ 4  WifiFailed     │
                       (CMD=2，回到状态 1)     │    绿色呼吸        │ │    红色双闪        │
                                             └───────────────────┘ └─────────┬─────────┘
                                                                             │ 重新填写再配网
                                                                             ▼  (回到状态 2)
```

### 状态表

| 码 | 状态 | 含义 | RGB 表现 | 进入条件 |
|---|---|---|---|---|
| 0 | `Advertising` | BLE 广播中，等待手机连接 | 🔵 蓝色慢呼吸 | 上电；或 BLE 断开后 |
| 1 | `BleConnected` | 手机已连 BLE，等待写入凭据 | 🔵 蓝色常亮 | 手机建立 BLE 连接；或重配命令 |
| 2 | `WifiConnecting` | 已收到凭据，正在连 Wi-Fi | 🟡 黄色快闪 | 收到 `Command=1`（开始连接） |
| 3 | `WifiConnected` | Wi-Fi 连接成功并取得 IP | 🟢 绿色呼吸 | DHCP 拿到 IPv4 |
| 4 | `WifiFailed` | 连接失败（密码错/超时） | 🔴 红色双闪 | 连接失败或 15s 内未取得 IP |

> 实现：状态用无锁原子量（`state.rs` 的 `AtomicU8`），任意任务零成本读写；`led.rs` 按 20ms 帧率渲染，`ble.rs` 监视变化并 `notify` 手机，`wifi.rs` 写入连接结果。

---

## BLE GATT 协议

前后端唯一约定（128-bit UUID，基于 16-bit 别名 FF00~FF04）：

| 特征 | UUID | 属性 | 内容 |
|---|---|---|---|
| Service | `0000FF00-…` | — | 配网服务 |
| SSID | `0000FF01-…` | Write | Wi-Fi 名，32 字节 0 填充 |
| Password | `0000FF02-…` | Write | Wi-Fi 密码，64 字节 0 填充 |
| Command | `0000FF03-…` | Write | 1 字节：`1`=开始连接，`2`=清除重配 |
| Status | `0000FF04-…` | Read/Notify | 1 字节状态码（见上表 0~4） |

> 凭据用「定长 0 填充」单次写入（非分包），要求手机协商 MTU ≥ ~70；小程序连接后调 `setBLEMTU(247)`（安卓生效，iOS 自动协商）。固件按首个 NUL 截断还原字符串。

---

## 硬件与工具链

- **开发板**：ESP32-C6-DevKitC-1（板载 WS2812 RGB @ GPIO8，USB JTAG/Serial）
- **目标**：`riscv32imac-unknown-none-elf`（stable Rust，无需 xtensa 工具链）
- **烧录**：`cargo-espflash`
- 依赖兼容线：`esp-hal 1.0` + `esp-rtos 0.2` + `esp-radio 0.17`(wifi+ble+coex) + `trouble-host 0.5`(bt-hci 0.6)

---

## 构建与烧录（固件）

```bash
# 无线协议栈对时序敏感，务必 --release
cargo espflash flash --release --port <你的串口>
# 串口示例：/dev/serial/by-id/usb-Espressif_USB_JTAG_serial_debug_unit_*-if00
```

上电后板载 RGB **蓝色慢呼吸** = 已在广播，可被手机发现。

---

## 运行小程序（前端）

不需要微信开发者工具 GUI，用 `miniprogram-ci` 命令行预览：

```bash
cd miniprogram-prov
cp ci/config.example.json ci/config.json   # 填入你的 AppID
# 放好上传密钥 ci/private.key（mp.weixin.qq.com 下载），并把本机公网 IP 加白名单
npm install
QR=image npm run preview                    # 生成 ci/preview.png，看图器打开后微信扫码
```

详见 [`miniprogram-prov/README.md`](miniprogram-prov/README.md)。

---

## 端到端测试流程

1. 固件烧入并上电 → RGB 蓝色慢呼吸（状态 0）。
2. 微信扫预览二维码打开小程序 → 「扫描设备」→ 连接 `ESP32C6-PROV`（RGB → 蓝常亮，状态 1）。
3. 填 **2.4GHz** Wi-Fi 名/密码 → 「开始配网」（RGB → 黄快闪，状态 2）。
4. 成功 → 绿呼吸（状态 3）；失败 → 红双闪（状态 4）。小程序状态横幅与板子同步（来自 FF04 通知）。

---

## 后续可做（Roadmap）

- 凭据持久化到 NVS：重启免重配，自动重连。
- Wi-Fi 掉线自动重连；成功后停 BLE 广播省电（保留重配入口）。
- 安全：当前明文传密码，可加配对加密或应用层加密。
- iOS 端验证（MTU/长密码写入边界）。
- 上云：MQTT / HomeAssistant，或走 Matter over Thread；接入传感器做成真正的智能家居节点。
