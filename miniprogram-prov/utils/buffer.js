/**
 * 字节/ArrayBuffer 工具。
 * 微信小程序没有 TextEncoder，这里自实现 UTF-8 编码，兼容中文 SSID。
 */

/** 将字符串按 UTF-8 编码为字节数组 */
function utf8Encode(str) {
  const out = [];
  for (let i = 0; i < str.length; i++) {
    let c = str.charCodeAt(i);
    if (c < 0x80) {
      out.push(c);
    } else if (c < 0x800) {
      out.push(0xc0 | (c >> 6), 0x80 | (c & 0x3f));
    } else if (c >= 0xd800 && c <= 0xdbff) {
      // 代理对（emoji 等 4 字节字符）
      const c2 = str.charCodeAt(++i);
      const cp = 0x10000 + ((c & 0x3ff) << 10) + (c2 & 0x3ff);
      out.push(0xf0 | (cp >> 18), 0x80 | ((cp >> 12) & 0x3f), 0x80 | ((cp >> 6) & 0x3f), 0x80 | (cp & 0x3f));
    } else {
      out.push(0xe0 | (c >> 12), 0x80 | ((c >> 6) & 0x3f), 0x80 | (c & 0x3f));
    }
  }
  return out;
}

/**
 * 字符串 → 定长 0 填充 ArrayBuffer。
 * 与固件端约定一致：SSID 32 字节、密码 64 字节，不足补 0，固件按首个 NUL 截断。
 */
function strToPaddedBuffer(str, length) {
  const bytes = utf8Encode(str);
  const buf = new Uint8Array(length); // 默认全 0
  for (let i = 0; i < Math.min(bytes.length, length); i++) {
    buf[i] = bytes[i];
  }
  return buf.buffer;
}

/** 单字节 → ArrayBuffer（用于命令特征） */
function byteToBuffer(b) {
  return new Uint8Array([b & 0xff]).buffer;
}

/** ArrayBuffer → 字节数组（用于解析 notify） */
function bufToBytes(buffer) {
  return Array.prototype.slice.call(new Uint8Array(buffer));
}

module.exports = { utf8Encode, strToPaddedBuffer, byteToBuffer, bufToBytes };
