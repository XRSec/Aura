import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { createRequire } from 'node:module';
import { fileURLToPath } from 'node:url';

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const repoRoot = path.resolve(__dirname, '..');
const require = createRequire(import.meta.url);
const PathUtils = require(path.join(repoRoot, 'src/path-utils.js'));

test('detectPlatform & platformClassName cover macOS, Windows, and Linux', () => {
  assert.equal(PathUtils.detectPlatform({ userAgentDataPlatform: 'macOS' }), 'macos');
  assert.equal(PathUtils.detectPlatform({ platform: 'MacIntel' }), 'macos');
  assert.equal(PathUtils.detectPlatform({ userAgent: 'Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7)' }), 'macos');

  assert.equal(PathUtils.detectPlatform({ userAgentDataPlatform: 'Windows' }), 'windows');
  assert.equal(PathUtils.detectPlatform({ platform: 'Win32' }), 'windows');
  assert.equal(PathUtils.detectPlatform({ userAgent: 'Mozilla/5.0 (Windows NT 10.0; Win64; x64)' }), 'windows');

  assert.equal(PathUtils.detectPlatform({ userAgentDataPlatform: 'Linux' }), 'linux');
  assert.equal(PathUtils.detectPlatform({ platform: 'Linux x86_64' }), 'linux');
  assert.equal(PathUtils.detectPlatform({ userAgent: 'Mozilla/5.0 (X11; Linux x86_64)' }), 'linux');

  assert.equal(PathUtils.platformClassName('macos'), 'is-macos');
  assert.equal(PathUtils.platformClassName('windows'), 'is-windows');
  assert.equal(PathUtils.platformClassName('linux'), 'is-linux');
  assert.equal(PathUtils.platformClassName('unknown'), 'is-linux');
});

test('formatCompactPath handles Windows drive paths, case-insensitive fsRoot, and Unix paths', () => {
  // Windows user home & workspace paths
  assert.equal(
    PathUtils.formatCompactPath('C:\\Users\\alice\\Projects\\foo\\src\\index.js'),
    'src/index.js'
  );
  assert.equal(
    PathUtils.formatCompactPath('C:\\Users\\alice\\Projects\\foo'),
    '~/Projects/foo'
  );
  assert.equal(
    PathUtils.formatCompactPath('C:/Users/alice/docs/a.md'),
    '~/docs/a.md'
  );
  assert.equal(
    PathUtils.formatCompactPath('C:\\Users\\alice'),
    '~'
  );

  // Case-insensitive configured fsRoot on Windows
  assert.equal(
    PathUtils.formatCompactPath('C:\\Users\\Alice\\CustomRepo\\lib\\util.ts', 'c:/users/alice/customrepo/'),
    'lib/util.ts'
  );
  // Generic home-only fsRoot is ignored so full ~/... or workspace shortening applies
  assert.equal(
    PathUtils.formatCompactPath('C:\\Users\\alice\\docs\\a.md', 'C:\\Users\\alice'),
    '~/docs/a.md'
  );

  // Non-Users Windows drive paths
  assert.equal(
    PathUtils.formatCompactPath('D:\\Projects\\my-app\\src\\index.js'),
    'src/index.js'
  );
  assert.equal(
    PathUtils.formatCompactPath('D:\\Work\\repo\\src\\app.ts'),
    'src/app.ts'
  );
  assert.equal(
    PathUtils.formatCompactPath('D:\\Data\\notes.txt'),
    'D:/Data/notes.txt'
  );
  assert.equal(
    PathUtils.formatCompactPath('file:///C:/Users/alice/notes.md'),
    '~/notes.md'
  );

  // macOS & Linux preservation
  assert.equal(
    PathUtils.formatCompactPath('/Users/alice/Projects/aura/src/renderer.js'),
    'src/renderer.js'
  );
  assert.equal(
    PathUtils.formatCompactPath('/home/alice/Projects/aura/src/main.rs'),
    'src/main.rs'
  );
  assert.equal(
    PathUtils.formatCompactPath('/home/alice/.config/aura/config.json'),
    '~/.config/aura/config.json'
  );
  assert.equal(
    PathUtils.formatCompactPath('~/Documents/notes.txt'),
    '~/Documents/notes.txt'
  );
  assert.equal(
    PathUtils.formatCompactPath('~/Projects/aura/README.md'),
    'README.md'
  );
});

test('extractCodemodeFirstPath extracts Windows & Unix paths and skips scratch/temp paths', () => {
  // Backslash & forward-slash Windows paths in code
  assert.equal(
    PathUtils.extractCodemodeFirstPath({
      params: {
        code: 'await tools.read({ path: "C:\\\\Users\\\\alice\\\\Projects\\\\app\\\\src\\\\main.rs" });'
      }
    }),
    'src/main.rs'
  );
  assert.equal(
    PathUtils.extractCodemodeFirstPath({
      params: {
        code: 'const root = "D:/Work/repo"; await tools.read({ path: `${root}/src/app.ts` });'
      }
    }),
    'src/app.ts'
  );
  assert.equal(
    PathUtils.extractCodemodeFirstPath({
      params: {
        code: 'const p = "C:/Users/alice/notes/todo.md"; await tools.read({ path: p });'
      }
    }),
    '~/notes/todo.md'
  );

  // Ignore scratch & temp paths on both Windows and Unix
  assert.equal(
    PathUtils.extractCodemodeFirstPath({
      firstPath: 'C:\\Users\\alice\\target\\aura_123\\scratch.txt',
      params: {
        code: [
          'await tools.write({ path: "C:\\\\Users\\\\alice\\\\AppData\\\\Local\\\\Temp\\\\tmp1.txt", content: "x" });',
          'await tools.write({ path: "C:\\\\Windows\\\\Temp\\\\tmp2.txt", content: "y" });',
          'await tools.read({ path: "C:\\\\Users\\\\alice\\\\Projects\\\\app\\\\Cargo.toml" });'
        ].join('\n')
      }
    }),
    'Cargo.toml'
  );

  assert.equal(
    PathUtils.extractCodemodeFirstPath({
      firstPath: '/tmp/scratch.txt',
      params: {
        code: [
          'await tools.read({ path: "/Users/alice/target/aura_1/build.log" });',
          'await tools.read({ path: "/home/alice/Projects/app/package.json" });'
        ].join('\n')
      }
    }),
    'package.json'
  );
});

test('redactSensitivePaths redacts macOS, Linux, and Windows user home paths', () => {
  assert.equal(
    PathUtils.redactSensitivePaths('Error reading /Users/alice/secret/key.pem'),
    'Error reading /Users/[username]/secret/key.pem'
  );
  assert.equal(
    PathUtils.redactSensitivePaths('Error reading /home/bob/.ssh/id_ed25519'),
    'Error reading /home/[username]/.ssh/id_ed25519'
  );
  assert.equal(
    PathUtils.redactSensitivePaths('File C:\\Users\\alice\\Projects\\app\\env.txt'),
    'File C:\\Users\\[username]\\Projects\\app\\env.txt'
  );
  assert.equal(
    PathUtils.redactSensitivePaths('File D:/Users/carol/Documents/a.txt'),
    'File D:/Users/[username]/Documents/a.txt'
  );
  const jsonEscaped = JSON.stringify({ path: 'C:\\Users\\alice\\docs\\a.txt' });
  const redactedJson = PathUtils.redactSensitivePaths(jsonEscaped);
  assert.deepEqual(JSON.parse(redactedJson), { path: 'C:\\Users\\[username]\\docs\\a.txt' });
});

test('getPlatformPlaceholders & tunnelBinaryFallback adapt cleanly for Windows, macOS, and Linux in en and zh', () => {
  const winEn = PathUtils.getPlatformPlaceholders('windows', 'en');
  const winZh = PathUtils.getPlatformPlaceholders('windows', 'zh-CN');
  assert.match(winEn.fsRoot, /C:\\Users\\yourname\\Projects/);
  assert.match(winZh.fsRoot, /C:\\Users\\yourname\\Projects/);
  assert.match(winEn.piBinaryPath, /%APPDATA%\\npm\\pi\.cmd/);
  assert.match(winEn.cfConfigPath, /%USERPROFILE%\\\.cloudflared\\config\.yml/);
  assert.match(winEn.shellAllow, /dir/);
  assert.match(winEn.shellDeny, /del/);

  const macEn = PathUtils.getPlatformPlaceholders('macos', 'en');
  assert.match(macEn.fsRoot, /\/Users\/yourname\/Projects/);
  assert.match(macEn.piBinaryPath, /\.nvm\/versions\/node/);
  assert.equal(macEn.cfConfigPath, '~/.cloudflared/config.yml');

  const linuxZh = PathUtils.getPlatformPlaceholders('linux', 'zh-CN');
  assert.match(linuxZh.fsRoot, /\/home\/yourname\/Projects/);
  assert.match(linuxZh.shellAllow, /ls/);

  assert.equal(PathUtils.tunnelBinaryFallback('cloudflare-named', 'windows'), 'cloudflared.exe');
  assert.equal(PathUtils.tunnelBinaryFallback('openai', 'windows'), 'tunnel-client.exe');
  assert.equal(PathUtils.tunnelBinaryFallback('tailscale-funnel', 'windows'), 'tailscale.exe');
  assert.equal(PathUtils.tunnelBinaryFallback('cloudflare-named', 'macos'), 'cloudflared');
  assert.equal(PathUtils.tunnelBinaryFallback('openai', 'linux'), 'tunnel-client');
  assert.equal(PathUtils.tunnelBinaryFallback('tailscale-funnel', 'macos'), 'tailscale');
  assert.equal(PathUtils.tunnelBinaryFallback('tailscale-funnel', 'linux'), 'tailscale');
});

test('integration checks: pi-worker windowsHide and index.html platform CSS/script wiring', () => {
  const workerSrc = fs.readFileSync(path.join(repoRoot, 'src-tauri/pi-worker.cjs'), 'utf8');
  assert.match(workerSrc, /windowsHide:\s*true/);

  const htmlSrc = fs.readFileSync(path.join(repoRoot, 'src/index.html'), 'utf8');
  assert.match(htmlSrc, /:root\.is-macos\s+\.sidebar-traffic-bar\s*\{[^}]*padding:\s*0\s+14px\s+0\s+76px/);
  assert.match(htmlSrc, /\.sidebar-traffic-bar\s*\{[^}]*padding:\s*0\s+14px/);
  assert.match(htmlSrc, /<script src="\.\/path-utils\.js"><\/script>\s*<script src="\.\/renderer\.js"><\/script>/);
  assert.match(htmlSrc, /id="fs-root"[^>]*data-dynamic-placeholder="true"/);
  assert.match(htmlSrc, /id="pi-binary-path"[^>]*data-dynamic-placeholder="true"/);
});

test('Capabilities panel: 3 collapsible sections default collapsed with switch stopPropagation, slider sync & i18n', () => {
  const htmlSrc = fs.readFileSync(path.join(repoRoot, 'src/index.html'), 'utf8');
  const rendererSrc = fs.readFileSync(path.join(repoRoot, 'src/renderer.js'), 'utf8');

  // 1. Aura Core Tools
  assert.match(
    htmlSrc,
    /<div class="section-block" id="core-tools-block">[\s\S]*?<div class="disclosure-head" id="core-tools-disclosure-btn" role="button" tabindex="0" aria-expanded="false" aria-controls="core-tools-disclosure-body">/
  );
  assert.match(htmlSrc, /id="default-tools-summary"/);
  assert.match(htmlSrc, /id="core-tools-toggle-label"[^>]*data-i18n="Expand"/);
  assert.match(htmlSrc, /id="default-capabilities-toggle"[^>]*role="switch"/);
  assert.match(
    htmlSrc,
    /<div class="disclosure-body" id="core-tools-disclosure-body"[^>]*>\s*<div class="core-tools-grid" id="default-tools-panel">/
  );
  assert.doesNotMatch(htmlSrc, /id="core-tools-disclosure-body"[^>]*class="[^"]*is-open/);

  // 2. Pi Extensions & Tool Allowlist
  assert.match(
    htmlSrc,
    /<div class="section-block" id="pi-tools-panel">[\s\S]*?<button type="button" class="disclosure-head" id="pi-tools-disclosure-btn" aria-expanded="false" aria-controls="pi-tools-disclosure-body">/
  );
  assert.match(htmlSrc, /id="pi-tools-summary"/);
  assert.match(htmlSrc, /id="pi-tools-toggle-label"[^>]*data-i18n="Expand"/);
  assert.match(htmlSrc, /<div class="disclosure-body" id="pi-tools-disclosure-body"/);
  assert.doesNotMatch(htmlSrc, /id="pi-tools-disclosure-body"[^>]*class="[^"]*is-open/);

  // 3. Local Tool Sandbox
  assert.match(
    htmlSrc,
    /<div class="section-block" id="local-sandbox-block">[\s\S]*?<button type="button" class="disclosure-head" id="local-sandbox-disclosure-btn" aria-expanded="false" aria-controls="local-sandbox-disclosure-body">/
  );
  assert.match(htmlSrc, /id="shell-status"/);
  assert.match(htmlSrc, /id="local-sandbox-toggle-label"[^>]*data-i18n="Expand"/);
  assert.match(htmlSrc, /<div class="disclosure-body" id="local-sandbox-disclosure-body"/);
  assert.doesNotMatch(htmlSrc, /id="local-sandbox-disclosure-body"[^>]*class="[^"]*is-open/);

  // Nested core-tools-grid CSS avoids double borders while preserving 2-column grid & superseded state
  assert.match(htmlSrc, /#core-tools-disclosure-body > #default-tools-panel\s*\{[^}]*border:\s*0/);
  assert.match(rendererSrc, /function syncCoreSupersededState\(\)/);
  assert.match(rendererSrc, /panel\.style\.display\s*=\s*coreEnabled\s*\?\s*'grid'\s*:\s*'none'/);

  // Switch stopPropagation & ignoreSelector, slider sync on local sandbox expand, i18n label sync
  assert.match(
    rendererSrc,
    /document\.getElementById\('default-capabilities-toggle'\)\?\.addEventListener\('click',\s*e\s*=>\s*\{\s*e\.stopPropagation\(\);/
  );
  assert.match(
    rendererSrc,
    /bindDisclosureToggle\('core-tools-disclosure-btn',\s*'core-tools-disclosure-body',\s*'core-tools-toggle-label',\s*\{\s*ignoreSelector:\s*'#default-capabilities-toggle'\s*\}\)/
  );
  assert.match(
    rendererSrc,
    /bindDisclosureToggle\('pi-tools-disclosure-btn',\s*'pi-tools-disclosure-body',\s*'pi-tools-toggle-label'\)/
  );
  assert.match(
    rendererSrc,
    /bindDisclosureToggle\('local-sandbox-disclosure-btn',\s*'local-sandbox-disclosure-body',\s*'local-sandbox-toggle-label',\s*\{\s*onToggle:\s*open\s*=>\s*\{\s*if\s*\(open\)\s*requestAnimationFrame\(updateAllSliders\);\s*\}\s*\}\)/
  );
  assert.match(rendererSrc, /function applyLanguage\(lang\)[\s\S]*syncDisclosureToggleLabels\(\)/);
  assert.match(rendererSrc, /'core-tools-disclosure-btn',\s*'core-tools-toggle-label'/);
  assert.match(rendererSrc, /'pi-tools-disclosure-btn',\s*'pi-tools-toggle-label'/);
  assert.match(rendererSrc, /'local-sandbox-disclosure-btn',\s*'local-sandbox-toggle-label'/);
});

test('Pi install guide disclosure card matches #cf-named-guide-card: default collapsed, 3 steps, copy, platform & i18n', () => {
  const htmlSrc = fs.readFileSync(path.join(repoRoot, 'src/index.html'), 'utf8');
  const rendererSrc = fs.readFileSync(path.join(repoRoot, 'src/renderer.js'), 'utf8');

  // Legacy always-expanded styles, markup, and copy listeners are removed
  assert.doesNotMatch(htmlSrc, /\.pi-install-(?:guide|head|title|cmd-row|cmd)\b/);
  assert.doesNotMatch(htmlSrc, /id="pi-install-guide"/);
  assert.doesNotMatch(rendererSrc, /#pi-install-guide\s+\.pi-copy-cmd-btn/);

  // Standalone #pi-install-guide-card placed after #pi-binary-path and before #core-tools-block
  const runtimeIdx = htmlSrc.indexOf('id="pi-runtime-controls"');
  const binIdx = htmlSrc.indexOf('id="pi-binary-path"');
  const cardIdx = htmlSrc.indexOf('id="pi-install-guide-card"');
  const coreIdx = htmlSrc.indexOf('id="core-tools-block"');
  assert.ok(runtimeIdx > 0 && binIdx > runtimeIdx && cardIdx > binIdx && coreIdx > cardIdx);

  const cardSection = htmlSrc.slice(htmlSrc.lastIndexOf('<div', cardIdx), coreIdx);
  assert.match(
    cardSection,
    /<div class="surface-group" id="pi-install-guide-card">\s*<button type="button" class="disclosure-head" id="pi-install-guide-btn" aria-expanded="false" aria-controls="pi-install-guide-body">/
  );
  assert.match(cardSection, /data-i18n="Pi CLI Installation Guide"/);
  assert.match(cardSection, /data-i18n="Requires Node\.js >= 22\.19 · npm \/ pnpm global install"/);
  assert.match(cardSection, /id="pi-install-guide-toggle-label"[^>]*data-i18n="Expand"/);
  assert.match(cardSection, /<div class="disclosure-body" id="pi-install-guide-body"><\/div>/);
  assert.doesNotMatch(cardSection, /id="pi-install-guide-body"[^>]*class="[^"]*is-open/);

  // Static header i18n keys
  assert.match(rendererSrc, /'Pi CLI Installation Guide':\s*'Pi CLI 安装指引'/);
  assert.match(
    rendererSrc,
    /'Requires Node\.js >= 22\.19 · npm \/ pnpm global install':\s*'需 Node\.js >= 22\.19 · 支持 npm \/ pnpm 全局安装'/
  );

  // Step card styling & clipboard copy behavior shared with renderCloudflareNamedGuide()
  assert.match(rendererSrc, /function renderGuideSteps\(container,\s*steps\)/);
  assert.match(rendererSrc, /background:var\(--bg-well\)/);
  assert.match(rendererSrc, /document\.createElement\('pre'\)/);
  assert.match(rendererSrc, /note\.className\s*=\s*'pref-hint'/);
  assert.match(
    rendererSrc,
    /navigator\.clipboard\.writeText\(step\.cmd\)[\s\S]*copyBtn\.textContent\s*=\s*t\('Copied ✓'\)[\s\S]*copyBtn\.classList\.add\('is-success'\)[\s\S]*showToast\(t\('Copy Failed'\),\s*'error'\)/
  );

  // 3 steps in renderPiInstallGuide() with platform-switched verify command and zh-CN / en copy
  assert.match(rendererSrc, /function renderPiInstallGuide\(\)/);
  assert.match(
    rendererSrc,
    /function renderPiInstallGuide\(\)[\s\S]*document\.getElementById\('pi-install-guide-body'\)/
  );
  assert.match(rendererSrc, /function renderPiInstallGuide\(\)[\s\S]*cmd:\s*'node -v'/);
  assert.match(
    rendererSrc,
    /function renderPiInstallGuide\(\)[\s\S]*cmd:\s*'npm install -g @earendil-works\/pi-coding-agent'/
  );
  assert.match(
    rendererSrc,
    /function renderPiInstallGuide\(\)[\s\S]*pnpm add -g @earendil-works\/pi-coding-agent/
  );
  assert.match(
    rendererSrc,
    /function renderPiInstallGuide\(\)[\s\S]*state\.platform\s*===\s*'windows'\s*\?\s*'where pi'\s*:\s*'which pi'/
  );
  assert.match(rendererSrc, /1\. 检查 Node\.js 版本（需 >= 22\.19）/);
  assert.match(rendererSrc, /1\. Check Node\.js version \(requires >= 22\.19\)/);
  assert.match(rendererSrc, /2\. 全局安装 Pi Coding Agent/);
  assert.match(rendererSrc, /2\. Install Pi Coding Agent globally/);
  assert.match(rendererSrc, /3\. 验证路径并在 Aura 中加载/);
  assert.match(rendererSrc, /3\. Verify binary path and reload in Aura/);
  assert.match(rendererSrc, /renderGuideSteps\(body,\s*steps\)/);

  // Disclosure binding, label sync, Pi mode visibility sync, and re-render when open
  assert.match(
    rendererSrc,
    /bindDisclosureToggle\('pi-install-guide-btn',\s*'pi-install-guide-body',\s*'pi-install-guide-toggle-label',\s*\{\s*onToggle:\s*open\s*=>\s*\{\s*if\s*\(open\)\s*renderPiInstallGuide\(\);\s*\}\s*\}\)/
  );
  assert.match(rendererSrc, /'pi-install-guide-btn',\s*'pi-install-guide-toggle-label'/);
  assert.match(
    rendererSrc,
    /function syncCoreSupersededState\(\)[\s\S]*document\.getElementById\('pi-install-guide-card'\)[\s\S]*piInstallCard\.style\.display\s*=\s*piEnabled\s*\?\s*''\s*:\s*'none'/
  );
  assert.match(
    rendererSrc,
    /function applyLanguage\(lang\)[\s\S]*document\.getElementById\('pi-install-guide-body'\)\?\.classList\.contains\('is-open'\)\)[\s\S]*renderPiInstallGuide\(\)/
  );
  assert.match(
    rendererSrc,
    /tauriInvoke\('get_platform'\)[\s\S]*document\.getElementById\('pi-install-guide-body'\)\?\.classList\.contains\('is-open'\)\)[\s\S]*renderPiInstallGuide\(\)/
  );
});

test('cfConfigPath required UX & validation in cloudflare-named mode', () => {
  const htmlSrc = fs.readFileSync(path.join(repoRoot, 'src/index.html'), 'utf8');
  const rendererSrc = fs.readFileSync(path.join(repoRoot, 'src/renderer.js'), 'utf8');

  // Required badge, hint, and aria-required in HTML
  assert.match(
    htmlSrc,
    /<div class="pref-row" id="row-cf-config">[\s\S]*?id="cf-config-required-badge"[^>]*data-i18n="Required"[\s\S]*?id="cf-config-required-hint"[\s\S]*?id="cf-config-path"[^>]*aria-required="true"/
  );

  // Placeholders in path-utils do not suggest optionality
  for (const os of ['windows', 'macos', 'linux']) {
    for (const lang of ['en', 'zh-CN']) {
      const ph = PathUtils.getPlatformPlaceholders(os, lang);
      assert.doesNotMatch(ph.cfConfigPath, /optional|auto|留空|可选/i);
    }
  }

  // Validation in saveDirtyChanges & toggleBridgeService
  assert.match(
    rendererSrc,
    /async function saveDirtyChanges[\s\S]*?domains\.includes\('network'\)[\s\S]*?cur\.tunnelMode\s*===\s*'cloudflare-named'\s*&&\s*!String\(cur\.cfConfigPath\s*\|\|\s*''\)\.trim\(\)[\s\S]*?setWorkspace\('tunnel'\)[\s\S]*?showToast\(t\('Please select or enter a Cloudflare config file path \(config\.yml\)\.'\),\s*'warning'\)[\s\S]*?document\.getElementById\('cf-config-path'\)\?\.focus\(\);\s*return;/
  );
  assert.match(
    rendererSrc,
    /async function toggleBridgeService\(\)[\s\S]*?if\s*\(!isCurrentlyRunning\)[\s\S]*?savedMode\s*===\s*'cloudflare-named'\s*&&\s*!savedCfConfig[\s\S]*?setWorkspace\('tunnel'\)[\s\S]*?document\.getElementById\('cf-config-path'\)\?\.focus\(\);\s*return;/
  );
  assert.match(rendererSrc, /'Required':\s*'必填'/);
  assert.match(rendererSrc, /'Please select or enter a Cloudflare config file path \(config\.yml\)\.':\s*'请填写或选择 Cloudflare 配置文件路径（config\.yml）'/);
});

test('Tailscale Funnel UI, funnelPort selector, shim & collapsible guide card', () => {
  const htmlSrc = fs.readFileSync(path.join(repoRoot, 'src/index.html'), 'utf8');
  const rendererSrc = fs.readFileSync(path.join(repoRoot, 'src/renderer.js'), 'utf8');
  const shimSrc = fs.readFileSync(path.join(repoRoot, 'src/tauri-shim.js'), 'utf8');

  // Tunnel mode option and funnelPort row
  assert.match(
    htmlSrc,
    /<select class="field-select" id="tunnel-mode-select"[\s\S]*?<option value="tailscale-funnel"[^>]*>Tailscale Funnel \(Permanent \*\.ts\.net\)<\/option>/
  );
  assert.match(
    htmlSrc,
    /<div class="pref-row" id="row-funnel-port"[^>]*>[\s\S]*?<select class="field-select is-mono" id="funnel-port-select"[\s\S]*?<option value="443"[^>]*>443 \(Default\)<\/option>[\s\S]*?<option value="8443">8443<\/option>[\s\S]*?<option value="10000">10000<\/option>/
  );
  assert.match(htmlSrc, /id="ts-funnel-status-hint"/);

  // Collapsible #ts-funnel-guide-card sibling after #cf-named-guide-card, default collapsed
  const cfCardIdx = htmlSrc.indexOf('id="cf-named-guide-card"');
  const tsCardIdx = htmlSrc.indexOf('id="ts-funnel-guide-card"');
  assert.ok(cfCardIdx > 0 && tsCardIdx > cfCardIdx);
  const tsCardSection = htmlSrc.slice(tsCardIdx, tsCardIdx + 900);
  assert.match(
    tsCardSection,
    /id="ts-funnel-guide-card"[^>]*>\s*<button type="button" class="disclosure-head" id="ts-funnel-guide-btn" aria-expanded="false" aria-controls="ts-funnel-guide-body">/
  );
  assert.match(tsCardSection, /id="ts-funnel-guide-toggle-label"[^>]*data-i18n="Expand"/);
  assert.match(tsCardSection, /<div class="disclosure-body" id="ts-funnel-guide-body"><\/div>/);
  assert.doesNotMatch(tsCardSection, /id="ts-funnel-guide-body"[^>]*class="[^"]*is-open/);

  // Renderer wiring: MODE_META, guide renderer, disclosure binding, status inspection, platform install cmds, i18n
  assert.match(rendererSrc, /'tailscale-funnel':\s*'Tailscale Funnel · \*\.ts\.net'/);
  assert.match(rendererSrc, /'Tailscale Funnel \(Permanent \*\.ts\.net\)':\s*'Tailscale Funnel（永久 \*\.ts\.net 域名）'/);
  assert.match(rendererSrc, /'Funnel HTTPS Port':\s*'Funnel HTTPS 端口'/);
  assert.match(rendererSrc, /function renderTailscaleFunnelGuide\(\)/);
  assert.match(rendererSrc, /renderGuideSteps\(tsGuideBody,\s*steps\)/);
  assert.match(rendererSrc, /brew install --cask tailscale/);
  assert.match(rendererSrc, /winget install Tailscale\.Tailscale/);
  assert.match(rendererSrc, /https:\/\/tailscale\.com\/install\.sh/);
  assert.match(rendererSrc, /tailscale funnel --https=\$\{funnelPort\}/);
  assert.match(rendererSrc, /https:\/\/tailscale\.com\/download/);
  assert.match(
    rendererSrc,
    /bindDisclosureToggle\('ts-funnel-guide-btn',\s*'ts-funnel-guide-body',\s*'ts-funnel-guide-toggle-label',\s*\{\s*onToggle:\s*open\s*=>\s*\{\s*if\s*\(open\)\s*renderTailscaleFunnelGuide\(\);\s*\}\s*\}\)/
  );
  assert.match(rendererSrc, /'ts-funnel-guide-btn',\s*'ts-funnel-guide-toggle-label'/);
  assert.match(rendererSrc, /window\.api\.inspectTailscaleStatus/);

  // Tauri shim wiring
  assert.match(shimSrc, /inspectTailscaleStatus:\s*\(binaryPath,\s*funnelPort\)\s*=>\s*invoke\('inspect_tailscale_status'/);
  assert.match(shimSrc, /'tailscale-funnel':\s*\{[\s\S]*?funnelPort:\s*443/);
});

test('Cloudflare Named Tunnel auto-fills empty cfConfigPath & wires Safety Control + Pairing Code UI', () => {
  const htmlSrc = fs.readFileSync(path.join(repoRoot, 'src/index.html'), 'utf8');
  const rendererSrc = fs.readFileSync(path.join(repoRoot, 'src/renderer.js'), 'utf8');
  const shimSrc = fs.readFileSync(path.join(repoRoot, 'src/tauri-shim.js'), 'utf8');

  // A-3: reloadCfConfigFiles auto-fills empty input with configs[0] and refreshes hostnames
  assert.match(
    rendererSrc,
    /async function reloadCfConfigFiles\(\)\s*\{[\s\S]*?if \(!configInput\.value\.trim\(\)\)\s*\{\s*configInput\.value = configs\[0\];\s*autoFilled = true;\s*\}[\s\S]*?if \(autoFilled\)\s*\{\s*await reloadCfHostnames\(\);\s*updateDirtyState\(\);\s*\}/
  );

  // P0-2 & P0-3 UI elements
  assert.match(htmlSrc, /id="safety-control-block"/);
  assert.match(htmlSrc, /id="kill-switch-toggle"/);
  assert.match(htmlSrc, /id="safety-profile-segmented"/);
  assert.match(htmlSrc, /data-safety-profile="readonly"/);
  assert.match(htmlSrc, /data-safety-profile="standard"/);
  assert.match(htmlSrc, /data-safety-profile="power"/);
  assert.match(htmlSrc, /id="generate-pairing-code-btn"/);
  assert.match(htmlSrc, /id="pairing-code-display"/);
  assert.match(htmlSrc, /Auto: CIMD \+ DCR \+ PKCE/);

  // Tauri shim bindings
  assert.match(shimSrc, /getSafetyState:\s*\(\)\s*=>\s*invoke\('get_safety_state'\)/);
  assert.match(shimSrc, /setKillSwitch:\s*engaged\s*=>\s*invoke\('set_kill_switch'/);
  assert.match(shimSrc, /setSecurityProfile:\s*profile\s*=>\s*invoke\('set_security_profile'/);
  assert.match(shimSrc, /generatePairingCode:\s*\(\)\s*=>\s*invoke\('generate_pairing_code'\)/);
  assert.match(shimSrc, /onSafetyStateChanged:\s*callback\s*=>\s*on\('safety-state-changed'/);
});

test('Lazy Mode preset, Extra Mounted Folders, Checkpoints, and Doctor UI + IPC wiring', () => {
  const htmlSrc = fs.readFileSync(path.join(repoRoot, 'src/index.html'), 'utf8');
  const rendererSrc = fs.readFileSync(path.join(repoRoot, 'src/renderer.js'), 'utf8');
  const shimSrc = fs.readFileSync(path.join(repoRoot, 'src/tauri-shim.js'), 'utf8');

  // Lazy mode + multi-folder + sensitive guard UI
  assert.match(htmlSrc, /data-safety-profile="power"[^>]*data-i18n="Power \(Lazy\)"/);
  assert.match(htmlSrc, /id="lazy-mode-preset-btn"/);
  assert.match(htmlSrc, /id="pick-fs-root-btn"/);
  assert.match(htmlSrc, /id="add-mounted-folder-btn"/);
  assert.match(htmlSrc, /id="mounted-folders-list"/);
  assert.match(htmlSrc, /id="protect-sensitive-toggle"/);

  // Checkpoints & Doctor tabs
  assert.match(htmlSrc, /id="log-subtab-checkpoints"[^>]*data-stream="checkpoints"/);
  assert.match(htmlSrc, /id="log-subtab-doctor"[^>]*data-stream="doctor"/);
  assert.match(htmlSrc, /id="checkpoints-container"/);
  assert.match(htmlSrc, /id="doctor-container"/);

  // Renderer handlers + i18n
  assert.match(rendererSrc, /'Power \(Lazy\)':\s*'强力 \(懒人\)'/);
  assert.match(rendererSrc, /function renderMountedFolders\(\)/);
  assert.match(rendererSrc, /async function renderCheckpointsPanel\(\)/);
  assert.match(rendererSrc, /async function renderDoctorPanel\(\)/);

  // Tauri shim bindings
  assert.match(shimSrc, /pickFolder:\s*\(\)\s*=>\s*invoke\('pick_folder'\)/);
  assert.match(shimSrc, /listCheckpoints:\s*\(\)\s*=>\s*invoke\('list_checkpoints'\)/);
  assert.match(shimSrc, /restoreCheckpoint:\s*id\s*=>\s*invoke\('restore_checkpoint'/);
  assert.match(shimSrc, /clearCheckpoints:\s*\(\)\s*=>\s*invoke\('clear_checkpoints'\)/);
  assert.match(shimSrc, /runDoctor:\s*\(\)\s*=>\s*invoke\('run_doctor'\)/);
});
