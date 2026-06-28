/**
 * 命令行生成预览二维码（无需微信开发者工具 GUI）。
 *   用法: npm run preview [-- "备注说明"]
 * 二维码会直接打印到终端（可用微信扫），同时保存到 ci/preview.png。
 *
 * 前置条件（一次性，账号侧）：
 *   1. mp.weixin.qq.com 注册小程序，拿到 AppID → 填入 ci/config.json
 *   2. 开发 → 开发管理 → 开发设置 → 小程序代码上传：生成并下载“上传密钥”，存为 ci/private.key
 *   3. 同页把本机公网 IP 加入 IP 白名单（否则报 IP 不在白名单）
 */
const ci = require('miniprogram-ci');
const path = require('path');
const fs = require('fs');

const dir = __dirname;
const root = path.resolve(dir, '..');

function need(file, hint) {
  const p = path.join(dir, file);
  if (!fs.existsSync(p)) {
    console.error(`✗ 缺少 ci/${file}：${hint}`);
    process.exit(1);
  }
  return p;
}

const cfg = require(need('config.json', '复制 ci/config.example.json 为 ci/config.json 并填 appid'));
const privateKeyPath = need('private.key', '在 mp.weixin.qq.com 下载“上传密钥”存为此文件');

const project = new ci.Project({
  appid: cfg.appid,
  type: 'miniProgram',
  projectPath: root,
  privateKeyPath,
  ignores: ['node_modules/**/*', 'ci/**/*', '.git/**/*'],
});

// QR 输出模式：默认终端二维码；设 QR=image 时生成 ci/preview.png 供扫码。
const qrMode = process.env.QR === 'image' ? 'image' : 'terminal';

(async () => {
  const desc = process.argv[2] || 'BLE 配网预览';
  console.log(`→ 正在为 ${cfg.appid} 生成预览（${desc}，QR=${qrMode}）…`);
  await ci.preview({
    project,
    desc,
    setting: { es6: true, es7: true, minify: true, autoPrefixWXSS: true },
    qrcodeFormat: qrMode,
    qrcodeOutputDest: path.join(dir, 'preview.png'),
    robot: cfg.robot || 1,
    onProgressUpdate: () => {},
  });
  if (qrMode === 'image') {
    console.log('\n✓ 二维码图片已保存：ci/preview.png，用微信扫码真机运行。');
  } else {
    console.log('\n✓ 上方终端二维码可直接用微信扫码运行；若终端不便扫码，改用 `QR=image npm run preview` 生成图片。');
  }
})().catch((e) => {
  console.error('✗ 预览失败：', e.message || e);
  process.exit(1);
});
