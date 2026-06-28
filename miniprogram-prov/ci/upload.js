/**
 * 命令行上传体验版（无需开发者工具 GUI）。
 *   用法: npm run upload [-- "版本备注"]
 * 上传后在 mp.weixin.qq.com → 版本管理 → 开发版本 中设为体验版。
 * 前置条件同 preview.js（AppID + ci/private.key + IP 白名单）。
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

(async () => {
  const version = cfg.version || '1.0.0';
  const desc = process.argv[2] || `配网版本 ${version}`;
  console.log(`→ 正在上传 ${cfg.appid} v${version}（${desc}）…`);
  await ci.upload({
    project,
    version,
    desc,
    setting: { es6: true, es7: true, minify: true, autoPrefixWXSS: true },
    robot: cfg.robot || 1,
    onProgressUpdate: () => {},
  });
  console.log('\n✓ 上传成功。去 mp.weixin.qq.com → 版本管理 设为体验版即可。');
})().catch((e) => {
  console.error('✗ 上传失败：', e.message || e);
  process.exit(1);
});
