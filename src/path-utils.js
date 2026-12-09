(function (root, factory) {
  const api = factory();
  if (typeof module === 'object' && module.exports) {
    module.exports = api;
  }
  if (root) {
    root.AuraPathUtils = api;
  }
})(typeof globalThis !== 'undefined' ? globalThis : this, function () {
  'use strict';

  function normalizePlatform(raw) {
    const val = String(raw || '').trim().toLowerCase();
    if (!val) return '';
    if (val === 'win32' || val.includes('win')) return 'windows';
    if (val === 'darwin' || val === 'macos' || val.includes('mac') || val.includes('darwin')) return 'macos';
    if (val.includes('linux') || val.includes('x11')) return 'linux';
    return '';
  }

  function detectPlatform(env) {
    const hasExplicit = env && typeof env === 'object' && (
      'userAgentDataPlatform' in env ||
      'platform' in env ||
      'userAgent' in env
    );
    const nav = !hasExplicit && typeof navigator !== 'undefined' ? navigator : {};
    const uaDataPlatform = (env && env.userAgentDataPlatform) ?? nav.userAgentData?.platform ?? '';
    const platform = (env && env.platform) ?? nav.platform ?? '';
    const userAgent = (env && env.userAgent) ?? nav.userAgent ?? '';

    return (
      normalizePlatform(uaDataPlatform) ||
      normalizePlatform(platform) ||
      normalizePlatform(userAgent) ||
      'linux'
    );
  }

  function platformClassName(os) {
    const norm = normalizePlatform(os) || 'linux';
    return `is-${norm}`;
  }

  function normalizeForMatch(rawPath) {
    let text = String(rawPath || '').trim();
    if (!text) return '';
    text = text
      .replace(/^file:\/\/\/(?=[A-Za-z]:[\\/])/i, '')
      .replace(/^file:\/\//i, '');
    if (text.startsWith('\\\\')) {
      return '//' + text.slice(2).replace(/\\+/g, '/');
    }
    return text.replace(/\\+/g, '/');
  }

  function isWindowsDrivePath(p) {
    return /^[A-Za-z]:(?:\/|$)/.test(p);
  }

  function isGenericRoot(cfgRoot) {
    if (!cfgRoot || cfgRoot === '~' || cfgRoot === '/') return true;
    if (/^\/(?:Users|home)\/[^/]+$/i.test(cfgRoot)) return true;
    if (/^[A-Za-z]:\/Users\/[^/]+$/i.test(cfgRoot)) return true;
    if (/^[A-Za-z]:$/i.test(cfgRoot)) return true;
    return false;
  }

  function formatCompactPath(rawPath, fsRoot = '') {
    const p = normalizeForMatch(rawPath);
    if (!p) return '';

    const cfgRoot = normalizeForMatch(fsRoot).replace(/\/+$/, '');
    if (cfgRoot && !isGenericRoot(cfgRoot)) {
      if (isWindowsDrivePath(cfgRoot) && isWindowsDrivePath(p)) {
        if (p.toLowerCase().startsWith(cfgRoot.toLowerCase() + '/')) {
          return p.slice(cfgRoot.length + 1);
        }
      } else if (p.startsWith(cfgRoot + '/')) {
        return p.slice(cfgRoot.length + 1);
      }
    }

    const wsMatch = /^(?:\/(?:Users|home)\/[^/]+|[A-Za-z]:\/Users\/[^/]+|[A-Za-z]:(?!\/Users(?:\/|$))|~)\/(?:IDEA\.localized|Projects|Repos|Workspace|Workspaces|Code|Developer|GitHub|work|dev)\/[^/]+\/(.+)$/i.exec(p);
    if (wsMatch?.[1]) return wsMatch[1];

    const markerMatch = /^(?:\/(?:Users|home)\/[^/]+|[A-Za-z]:\/Users\/[^/]+|[A-Za-z]:(?!\/Users(?:\/|$))|~)\/(?:.+\/)?[^/]+\/((?:src-tauri|src|packages|apps|crates|docs|scripts|tests|\.github)\/.+|Cargo\.toml|package\.json|README[^/]*)$/i.exec(p);
    if (markerMatch?.[1]) return markerMatch[1];

    if (/^(?:\/(?:Users|home)\/[^/]+|[A-Za-z]:\/Users\/[^/]+)\/?$/i.test(p)) {
      return '~';
    }

    const homeMatch = /^(?:\/(?:Users|home)\/[^/]+|[A-Za-z]:\/Users\/[^/]+)\/(.+)$/i.exec(p);
    if (homeMatch?.[1]) return `~/${homeMatch[1]}`;

    return p;
  }

  function isIgnoredScratchPath(item) {
    const norm = normalizeForMatch(item);
    return (
      norm.includes('/target/aura_') ||
      norm.startsWith('/tmp/') ||
      /\/AppData\/Local\/Temp\//i.test(norm) ||
      /\/Windows\/Temp\//i.test(norm) ||
      /^[A-Za-z]:\/Temp\//i.test(norm)
    );
  }

  function extractCodemodeFirstPath(entry, fsRoot = '') {
    const candidates = [];
    if (typeof entry?.firstPath === 'string' && entry.firstPath.trim()) {
      candidates.push(entry.firstPath.trim());
    }
    const params = entry?.params || {};
    const code = typeof params.code === 'string'
      ? params.code
      : (typeof params.script === 'string' ? params.script : '');
    let rootVarValue = '';
    if (code) {
      const vars = new Map();
      const varRe = /\b(?:const|let|var)\s+([A-Za-z_$][A-Za-z0-9_$]*)\s*=\s*(["'`])([^"'`\n]+)\2/g;
      let vm;
      while ((vm = varRe.exec(code)) !== null) {
        vars.set(vm[1], vm[3]);
      }
      rootVarValue = vars.get('root') || '';
      const resolveTpl = str => str.replace(/\$\{\s*([A-Za-z_$][A-Za-z0-9_$]*)\s*\}/g, (_, k) => vars.get(k) ?? '');

      const propRe = /\b(?:path|file|filePath|newFilePath)\s*:\s*(["'`])([^"'`\n]+)\1/g;
      let pm;
      while ((pm = propRe.exec(code)) !== null) {
        const resolved = resolveTpl(pm[2]).trim();
        if (resolved) candidates.push(resolved);
      }
      const arrRe = /\bpaths\s*:\s*\[\s*(["'`])([^"'`\n]+)\1/g;
      while ((pm = arrRe.exec(code)) !== null) {
        const resolved = resolveTpl(pm[2]).trim();
        if (resolved) candidates.push(resolved);
      }
      const specKeyRe = /["']((?:src-tauri|src|packages|apps|crates|docs|scripts|tests)[\\/][^"'\s]+)["']\s*:/g;
      while ((pm = specKeyRe.exec(code)) !== null) {
        candidates.push(pm[1]);
      }
      const strPathRe = /(?:\$\{[A-Za-z_$][A-Za-z0-9_$]*\}[\\/]+|\/(?:Users|home)\/[^"\s'`]+\/|[A-Za-z]:[\\/]+[^"\s'`]+[\\/]+|~[\\/]+[^"\s'`]+[\\/]+)[^"\s'`;)]+/g;
      while ((pm = strPathRe.exec(code)) !== null) {
        const resolved = resolveTpl(pm[0]).trim();
        if (resolved && !resolved.endsWith('/') && !resolved.endsWith('\\')) {
          candidates.push(resolved);
        }
      }
    }
    const filtered = candidates.filter(item =>
      item &&
      item !== rootVarValue &&
      !isIgnoredScratchPath(item)
    );
    const chosen = filtered[0] || candidates.find(item => item && item !== rootVarValue) || '';
    return chosen ? formatCompactPath(chosen, fsRoot) : '';
  }

  function redactSensitivePaths(text) {
    return String(text ?? '')
      .replace(/\/Users\/[^/\s"'`]+/g, '/Users/[username]')
      .replace(/\/home\/[^/\s"'`]+/g, '/home/[username]')
      .replace(/([A-Za-z]:)(\\\\|\\|\/)Users\2[^/\s"'`\\]+/g, '$1$2Users$2[username]');
  }

  function tunnelBinaryFallback(mode, os) {
    const base = mode === 'openai'
      ? 'tunnel-client'
      : (mode === 'tailscale-funnel' ? 'tailscale' : 'cloudflared');
    return normalizePlatform(os) === 'windows' ? `${base}.exe` : base;
  }

  function getPlatformPlaceholders(os, lang) {
    const normOs = normalizePlatform(os) || 'linux';
    const zh = lang === 'zh-CN' || lang === 'zh';

    if (normOs === 'windows') {
      return {
        fsRoot: zh
          ? '例如 ~\\ 或 C:\\Users\\yourname\\Projects'
          : 'e.g. ~\\ or C:\\Users\\yourname\\Projects',
        piBinaryPath: zh
          ? '自动探测（如 %APPDATA%\\npm\\pi.cmd）'
          : 'Auto detect (e.g. %APPDATA%\\npm\\pi.cmd)',
        cfConfigPath: zh
          ? '例如 %USERPROFILE%\\.cloudflared\\config.yml'
          : 'e.g. %USERPROFILE%\\.cloudflared\\config.yml',
        customSslCertPath: zh
          ? '例如 C:\\certs\\fullchain.cer'
          : 'e.g. C:\\certs\\fullchain.cer',
        customSslKeyPath: zh
          ? '例如 C:\\certs\\domain.key'
          : 'e.g. C:\\certs\\domain.key',
        shellAllow: zh ? '例如 dir, git, npm' : 'e.g. dir, git, npm',
        shellDeny: zh ? '例如 del, format, rmdir' : 'e.g. del, format, rmdir',
      };
    }

    if (normOs === 'macos') {
      return {
        fsRoot: zh
          ? '例如 ~/ 或 /Users/yourname/Projects'
          : 'e.g. ~/ or /Users/yourname/Projects',
        piBinaryPath: zh
          ? '自动探测（如 ~/.nvm/versions/node/v20/bin/pi）'
          : 'Auto detect (e.g. ~/.nvm/versions/node/v20/bin/pi)',
        cfConfigPath: '~/.cloudflared/config.yml',
        customSslCertPath: zh
          ? '例如 ~/.acme.sh/domain_ecc/fullchain.cer'
          : '~/.acme.sh/domain_ecc/fullchain.cer',
        customSslKeyPath: zh
          ? '例如 ~/.acme.sh/domain_ecc/domain.key'
          : '~/.acme.sh/domain_ecc/domain.key',
        shellAllow: zh ? '例如 ls, git, npm' : 'e.g. ls, git, npm',
        shellDeny: zh ? '例如 rm, mkfs' : 'e.g. rm, mkfs',
      };
    }

    return {
      fsRoot: zh
        ? '例如 ~/ 或 /home/yourname/Projects'
        : 'e.g. ~/ or /home/yourname/Projects',
      piBinaryPath: zh
        ? '自动探测（如 ~/.nvm/versions/node/v20/bin/pi）'
        : 'Auto detect (e.g. ~/.nvm/versions/node/v20/bin/pi)',
      cfConfigPath: '~/.cloudflared/config.yml',
      customSslCertPath: zh
        ? '例如 ~/.acme.sh/domain_ecc/fullchain.cer'
        : '~/.acme.sh/domain_ecc/fullchain.cer',
      customSslKeyPath: zh
        ? '例如 ~/.acme.sh/domain_ecc/domain.key'
        : '~/.acme.sh/domain_ecc/domain.key',
      shellAllow: zh ? '例如 ls, git, npm' : 'e.g. ls, git, npm',
      shellDeny: zh ? '例如 rm, mkfs' : 'e.g. rm, mkfs',
    };
  }

  return {
    normalizePlatform,
    detectPlatform,
    platformClassName,
    formatCompactPath,
    extractCodemodeFirstPath,
    redactSensitivePaths,
    tunnelBinaryFallback,
    getPlatformPlaceholders,
  };
});
