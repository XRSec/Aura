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
  assert.equal(PathUtils.tunnelBinaryFallback('cloudflare-named', 'macos'), 'cloudflared');
  assert.equal(PathUtils.tunnelBinaryFallback('openai', 'linux'), 'tunnel-client');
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
