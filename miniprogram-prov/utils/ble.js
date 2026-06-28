/**
 * BLE 配网管理器：封装微信小程序 BLE 全流程，页面只需调用高层方法。
 *
 * 与固件 GATT 协议对齐（见固件 src/ble.rs）：
 *   Service FF00
 *     FF01 SSID      (Write)        32 字节 0 填充
 *     FF02 Password  (Write)        64 字节 0 填充
 *     FF03 Command   (Write)        1 字节：1=连接, 2=重配
 *     FF04 Status    (Read/Notify)  1 字节状态码 0~4
 */
const { strToPaddedBuffer, byteToBuffer, bufToBytes } = require('./buffer.js');

const DEVICE_NAME = 'ESP32C6-PROV'; // 固件广播名
const ALIAS = { SVC: 'FF00', SSID: 'FF01', PWD: 'FF02', CMD: 'FF03', STAT: 'FF04' };

/** 把 wx 回调式 API 包成 Promise */
function wxp(fn, opts = {}) {
  return new Promise((resolve, reject) => {
    fn(Object.assign({}, opts, { success: resolve, fail: reject }));
  });
}

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

/** 取 UUID 的 16-bit 别名（兼容微信返回的 128-bit 全格式与 16-bit 短格式） */
function aliasOf(uuid) {
  const u = (uuid || '').toUpperCase();
  // 128-bit: 0000FFxx-0000-1000-8000-00805F9B34FB → 第 5~8 位
  if (u.length >= 8 && u.charAt(8) === '-') return u.substr(4, 4);
  return u; // 16-bit 短格式
}

class BleProvisioner {
  constructor() {
    this.deviceId = '';
    this.serviceId = '';
    this.chars = {}; // { SSID, PWD, CMD, STAT } → 完整 characteristicId
    this._foundIds = new Set();
  }

  /** 打开蓝牙适配器（蓝牙未开会 reject） */
  openAdapter() {
    return wxp(wx.openBluetoothAdapter);
  }

  /**
   * 开始扫描，仅回调名称匹配 ESP32C6-PROV 的设备（去重）。
   * @param {(device) => void} onDevice
   */
  async startScan(onDevice) {
    this._foundIds.clear();
    wx.onBluetoothDeviceFound((res) => {
      res.devices.forEach((d) => {
        const name = d.name || d.localName || '';
        // 跨平台过滤：名字匹配 ESP32C6-PROV，或广播里带 FF00 服务 UUID。
        // iOS 偶尔不返回设备名，靠服务 UUID 兜底，避免漏扫。
        const advUuids = (d.advertisServiceUUIDs || []).map(aliasOf);
        const isTarget = name.indexOf(DEVICE_NAME) === 0 || advUuids.indexOf(ALIAS.SVC) >= 0;
        if (!isTarget) return;
        if (this._foundIds.has(d.deviceId)) return;        // 去重
        this._foundIds.add(d.deviceId);
        onDevice({ deviceId: d.deviceId, name: name || DEVICE_NAME, RSSI: d.RSSI });
      });
    });
    await wxp(wx.startBluetoothDevicesDiscovery, { allowDuplicatesKey: false, interval: 0 });
  }

  async stopScan() {
    try { await wxp(wx.stopBluetoothDevicesDiscovery); } catch (e) { /* 忽略 */ }
  }

  /**
   * 连接设备并完成服务/特征发现 + MTU 协商。
   * 成功后 this.chars 内含四个特征的 characteristicId。
   */
  async connect(deviceId) {
    this.deviceId = deviceId;
    await wxp(wx.createBLEConnection, { deviceId });

    // 安卓可主动调大 MTU 以便单次写入 64 字节密码；iOS 自动协商，调用失败可忽略。
    try { await wxp(wx.setBLEMTU, { deviceId, mtu: 247 }); } catch (e) { /* iOS 忽略 */ }

    await sleep(300); // 部分机型连接后需稍等再发现服务

    // 找到配网服务
    const { services } = await wxp(wx.getBLEDeviceServices, { deviceId });
    const svc = services.find((s) => aliasOf(s.uuid) === ALIAS.SVC);
    if (!svc) throw new Error('未找到配网服务 FF00');
    this.serviceId = svc.uuid;

    // 映射四个特征
    const { characteristics } = await wxp(wx.getBLEDeviceCharacteristics, {
      deviceId, serviceId: this.serviceId,
    });
    this.chars = {};
    characteristics.forEach((c) => {
      const a = aliasOf(c.uuid);
      if (a === ALIAS.SSID) this.chars.SSID = c.uuid;
      else if (a === ALIAS.PWD) this.chars.PWD = c.uuid;
      else if (a === ALIAS.CMD) this.chars.CMD = c.uuid;
      else if (a === ALIAS.STAT) this.chars.STAT = c.uuid;
    });
    if (!this.chars.SSID || !this.chars.PWD || !this.chars.CMD || !this.chars.STAT) {
      throw new Error('配网特征不全（FF01~FF04）');
    }
  }

  /**
   * 订阅状态特征 FF04，状态码变化时回调。
   * @param {(code:number) => void} onStatus
   */
  async enableStatusNotify(onStatus) {
    wx.onBLECharacteristicValueChange((res) => {
      if (aliasOf(res.characteristicId) !== ALIAS.STAT) return;
      const bytes = bufToBytes(res.value);
      if (bytes.length > 0) onStatus(bytes[0]);
    });
    await wxp(wx.notifyBLECharacteristicValueChange, {
      deviceId: this.deviceId,
      serviceId: this.serviceId,
      characteristicId: this.chars.STAT,
      state: true,
    });
  }

  /** 监听连接断开 */
  onConnectionLost(cb) {
    wx.onBLEConnectionStateChange((res) => {
      if (res.deviceId === this.deviceId && !res.connected) cb();
    });
  }

  _write(characteristicId, value) {
    return wxp(wx.writeBLECharacteristicValue, {
      deviceId: this.deviceId,
      serviceId: this.serviceId,
      characteristicId,
      value,
    });
  }

  /** 依次写入 SSID、密码，再下发“开始连接”命令 */
  async writeCredentials(ssid, password) {
    await this._write(this.chars.SSID, strToPaddedBuffer(ssid, 32));
    await sleep(120); // 写入间留间隔，兼容慢速从机
    await this._write(this.chars.PWD, strToPaddedBuffer(password, 64));
    await sleep(120);
    await this._write(this.chars.CMD, byteToBuffer(0x01)); // 1 = 开始连接
  }

  /** 下发“重配”命令（清空，回到等待凭据） */
  async sendReset() {
    await this._write(this.chars.CMD, byteToBuffer(0x02));
  }

  async disconnect() {
    if (!this.deviceId) return;
    try { await wxp(wx.closeBLEConnection, { deviceId: this.deviceId }); } catch (e) { /* 忽略 */ }
  }

  /** 页面卸载时彻底释放 */
  async destroy() {
    await this.disconnect();
    try { await wxp(wx.closeBluetoothAdapter); } catch (e) { /* 忽略 */ }
  }
}

module.exports = { BleProvisioner, DEVICE_NAME };
