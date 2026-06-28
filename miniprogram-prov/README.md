# ESP32-C6 BLE 配网小程序

微信小程序，通过蓝牙给 ESP32-C6 下发 Wi-Fi 凭据完成配网，配套固件 `esp32c6-wl-bl-demo`。
**全程命令行（miniprogram-ci），无需安装微信开发者工具 GUI。**

## 目录结构
```
miniprogram-prov/
├── app.json / app.js / app.wxss      小程序全局配置与样式
├── pages/index/                       配网主页面（扫描/连接/填凭据/状态）
├── utils/
│   ├── ble.js                         BLE 配网管理器（封装微信 BLE 全流程）
│   └── buffer.js                      UTF-8 定长编码工具
├── ci/
│   ├── preview.js                     命令行生成预览二维码
│   ├── upload.js                      命令行上传体验版
│   └── config.example.json            配置模板（复制为 config.json 填 appid）
└── package.json                       npm 脚本：preview / upload
```

## GATT 协议（与固件 `src/ble.rs` 对齐）
| 特征 | UUID(16-bit) | 属性 | 内容 |
|---|---|---|---|
| Service | FF00 | - | 配网服务 |
| SSID | FF01 | Write | 32 字节，0 填充 |
| Password | FF02 | Write | 64 字节，0 填充 |
| Command | FF03 | Write | 1 字节：1=开始连接, 2=重配 |
| Status | FF04 | Read/Notify | 状态码 0~4 |

状态码：0 广播中 / 1 已连接待凭据 / 2 连 Wi-Fi 中 / 3 成功 / 4 失败。

## 一次性准备（账号侧，无法省略）
1. 在 [mp.weixin.qq.com](https://mp.weixin.qq.com) 注册小程序，拿到 **AppID**。
2. 开发 → 开发管理 → 开发设置 → **小程序代码上传**：生成并下载「上传密钥」，存为 `ci/private.key`。
3. 同页把**本机公网 IP** 加入「IP 白名单」（否则报 IP 不在白名单）。
4. 复制配置并填 AppID：
   ```bash
   cp ci/config.example.json ci/config.json   # 然后编辑 appid
   ```

## 使用
```bash
npm install              # 安装 miniprogram-ci
npm run preview          # 生成预览二维码（直接打印到终端，用微信扫码真机运行）
npm run upload -- "v1"   # 可选：上传体验版
```
> 预览二维码也会存到 `ci/preview.png`。用扫码的那台手机（即你 adb 连的安卓机，需装微信）真机运行即可——小程序 BLE **只能真机测试**，模拟器不支持。

## 联调流程
1. 固件烧入开发板（`cargo espflash flash --release …`），上电后板载 RGB **蓝色慢闪** = 广播中。
2. `npm run preview` → 微信扫码打开小程序。
3. 点「扫描设备」→ 选中 `ESP32C6-PROV` 连接（RGB 变蓝色常亮）。
4. 填 Wi-Fi 名/密码（**仅 2.4GHz**，C6 不支持 5G）→「开始配网」。
5. 观察：RGB 黄闪→绿(成功)/红(失败)；小程序状态横幅同步（来自 FF04 notify）。

## 注意
- **MTU**：凭据用定长 0 填充单次写入，需 MTU≥~70。小程序已在连接后调 `setBLEMTU(247)`（安卓生效，iOS 自动协商），正常无需分包。
- 真机预览要看 console，可在小程序右上角「…」→ 打开调试；页面底部也有内置日志面板。
