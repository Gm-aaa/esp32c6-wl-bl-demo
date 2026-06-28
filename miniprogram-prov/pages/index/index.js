// 配网页面：负责 UI 与交互，BLE 细节委托给 utils/ble.js。
const { BleProvisioner, DEVICE_NAME } = require('../../utils/ble.js');

// 状态码 → 文案 + 颜色（与固件 ProvState 0~4 对齐）
const STATUS_MAP = {
  0: { text: 'BLE 广播中，等待连接', color: '#2196F3' },
  1: { text: '已连接，等待写入凭据', color: '#2196F3' },
  2: { text: '正在连接 Wi-Fi…', color: '#FB8C00' },
  3: { text: 'Wi-Fi 连接成功 🎉', color: '#43A047' },
  4: { text: '连接失败（密码错误或超时）', color: '#E53935' },
};

Page({
  data: {
    deviceNamePrefix: DEVICE_NAME,
    scanning: false,
    connecting: false,
    connected: false,
    devices: [],
    deviceName: '',
    ssid: '',
    password: '',
    statusText: '未连接',
    statusColor: '#90A4AE',
    logs: [],
  },

  onLoad() {
    this.ble = new BleProvisioner();
  },

  onUnload() {
    if (this.ble) this.ble.destroy();
  },

  // ---- 日志（页面底部展示，便于真机调试）----
  log(msg) {
    const ts = new Date().toTimeString().slice(0, 8);
    const logs = [`${ts}  ${msg}`, ...this.data.logs].slice(0, 12);
    this.setData({ logs });
  },

  // ---- 扫描 ----
  async onScanTap() {
    if (this.data.scanning) {
      await this.ble.stopScan();
      this.setData({ scanning: false });
      return;
    }
    try {
      await this.ble.openAdapter();
    } catch (e) {
      wx.showModal({ title: '蓝牙未开启', content: '请在系统设置中打开蓝牙后重试', showCancel: false });
      return;
    }
    this.setData({ devices: [], scanning: true });
    this.log('开始扫描…');
    await this.ble.startScan((dev) => {
      this.setData({ devices: [...this.data.devices, dev] });
      this.log(`发现 ${dev.name} (${dev.RSSI}dBm)`);
    });
  },

  // ---- 连接 ----
  async onConnectTap(e) {
    const deviceId = e.currentTarget.dataset.id;
    const dev = this.data.devices.find((d) => d.deviceId === deviceId);
    this.setData({ connecting: true });
    await this.ble.stopScan();
    this.setData({ scanning: false });
    wx.showLoading({ title: '连接中…' });
    try {
      await this.ble.connect(deviceId);
      await this.ble.enableStatusNotify((code) => this.onStatus(code));
      this.ble.onConnectionLost(() => this.onConnectionLost());
      this.setData({ connected: true, deviceName: dev ? dev.name : deviceId });
      this.log('连接成功，已订阅状态');
    } catch (err) {
      this.log('连接失败：' + (err.errMsg || err.message || err));
      wx.showModal({ title: '连接失败', content: String(err.errMsg || err.message || err), showCancel: false });
    } finally {
      this.setData({ connecting: false });
      wx.hideLoading();
    }
  },

  onConnectionLost() {
    if (!this.data.connected) return;
    this.log('设备已断开');
    this.setData({ connected: false, deviceName: '', statusText: '设备已断开', statusColor: '#90A4AE' });
  },

  // ---- 输入 ----
  onSsidInput(e) { this.setData({ ssid: e.detail.value }); },
  onPwdInput(e) { this.setData({ password: e.detail.value }); },

  // ---- 配网 ----
  async onProvisionTap() {
    const { ssid, password } = this.data;
    if (!ssid) {
      wx.showToast({ title: '请输入 Wi-Fi 名称', icon: 'none' });
      return;
    }
    wx.showLoading({ title: '下发凭据…' });
    try {
      await this.ble.writeCredentials(ssid, password);
      this.log(`已下发凭据 ssid=${ssid} 密码长度=${password.length}`);
      // 真实状态由固件 FF04 notify 回报，这里先乐观置为“连接中”
      this.applyStatus(2);
    } catch (err) {
      this.log('下发失败：' + (err.errMsg || err.message || err));
      wx.showModal({ title: '下发失败', content: '可能是 MTU 不足导致写入超长，请重试', showCancel: false });
    } finally {
      wx.hideLoading();
    }
  },

  async onResetTap() {
    try {
      await this.ble.sendReset();
      this.log('已发送重配命令');
    } catch (e) { this.log('重配失败：' + (e.errMsg || e)); }
  },

  async onDisconnectTap() {
    await this.ble.disconnect();
    this.onConnectionLost();
  },

  // ---- 状态回调 ----
  onStatus(code) {
    this.log(`状态通知：${code}`);
    this.applyStatus(code);
    if (code === 3) wx.showToast({ title: '配网成功', icon: 'success' });
  },

  applyStatus(code) {
    const s = STATUS_MAP[code] || { text: `未知状态(${code})`, color: '#90A4AE' };
    this.setData({ statusText: s.text, statusColor: s.color });
  },
});
