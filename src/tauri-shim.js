(() => {
  const root = typeof window !== 'undefined' ? window : globalThis;
  if (root.api) return;

  const tauri = root.__TAURI__;
  const invoke = tauri?.core?.invoke;
  const listen = tauri?.event?.listen;

  if (typeof invoke === 'function') {
    const on = (eventName, callback) => {
      if (typeof listen !== 'function' || typeof callback !== 'function') {
        return () => {};
      }
      let unlistenFn = null;
      let cancelled = false;
      listen(eventName, event => callback(event?.payload))
        .then(unlisten => {
          if (cancelled && typeof unlisten === 'function') {
            unlisten();
          } else {
            unlistenFn = unlisten;
          }
        })
        .catch(error => {
          console.error(`Failed to listen for ${eventName}:`, error);
        });
      return () => {
        cancelled = true;
        if (typeof unlistenFn === 'function') {
          try { unlistenFn(); } catch (_) {}
        }
      };
    };

    root.api = {
      saveSecret: secret => invoke('save_secret', { secret }),
      getConfig: mode => invoke('get_config', { mode: mode || null }),
      getPiCapabilities: () => invoke('get_pi_capabilities'),
      reloadPiWorker: () => invoke('reload_pi_worker'),
      getCfHostnames: customPath => invoke('get_cf_hostnames', { customPath: customPath || '' }),
      getListenAddresses: () => invoke('get_listen_addresses'),
      discoverCfConfigs: () => invoke('discover_cf_configs'),
      getServiceState: () => invoke('get_service_state'),
      toggleServiceState: connect => invoke('toggle_service_state', { connect }),
      startService: () => invoke('toggle_service_state', { connect: true }),
      stopService: () => invoke('toggle_service_state', { connect: false }),
      saveConfig: cfg => invoke('save_config', { cfg }),
      saveProviderConfig: (mode, updates) => invoke('save_provider_config', { mode, updates }),
      regenerateMcpPath: mode => invoke('regenerate_mcp_path', { mode: mode ?? null }),
      getTokens: () => invoke('get_tokens'),
      getActiveTokens: () => invoke('get_tokens'),
      getAppVersion: () => invoke('get_app_version'),
      logRuntime: (level, message) => invoke('log_runtime', { level, message }),
      getRecentLogs: () => invoke('get_recent_logs'),
      clearLogs: () => invoke('clear_recent_logs'),
      clearRecentLogs: () => invoke('clear_recent_logs'),
      revokeToken: token => invoke('revoke_token', { token }),
      restartTunnel: mode => invoke('restart_tunnel', { mode: mode || null }),
      openExternal: url => invoke('open_external', { url }),
      pickCfConfig: () => invoke('pick_cf_config'),
      inspectCfConfig: path => invoke('get_cf_hostnames', { customPath: path || '' }),
      discoverTunnelBinaries: mode => invoke('discover_tunnel_binaries', { mode }),
      inspectTailscaleStatus: (binaryPath, funnelPort) => invoke('inspect_tailscale_status', {
        binaryPath: binaryPath ?? null,
        funnelPort: funnelPort ?? null
      }),
      discoverAcmeCerts: () => invoke('discover_acme_certs'),
      pickCertFile: () => invoke('pick_cert_file'),
      pickKeyFile: () => invoke('pick_key_file'),
      pickFolder: () => invoke('pick_folder'),
      validateSslFiles: (certPath, keyPath) => invoke('validate_ssl_files', { certPath, keyPath }),
      getSafetyState: () => invoke('get_safety_state'),
      setKillSwitch: engaged => invoke('set_kill_switch', { engaged: Boolean(engaged) }),
      setSecurityProfile: profile => invoke('set_security_profile', { profile }),
      generatePairingCode: () => invoke('generate_pairing_code'),
      listCheckpoints: () => invoke('list_checkpoints'),
      restoreCheckpoint: id => invoke('restore_checkpoint', { id }),
      clearCheckpoints: () => invoke('clear_checkpoints'),
      runDoctor: () => invoke('run_doctor'),
      onUrlUpdated: callback => on('url-updated', callback),
      onServiceStateChanged: callback => on('service-state-changed', callback),
      onSafetyStateChanged: callback => on('safety-state-changed', callback),
      onMcpLog: callback => on('mcp-log', callback),
      onHttpLog: callback => on('http-log', callback),
      onTunnelLog: callback => on('tunnel-log', callback),
      onRuntimeLog: callback => on('runtime-log', callback)
    };
    return;
  }

  // Graceful no-op fallback when running outside Tauri (e.g., browser preview or static inspection)
  const stubProviderConfigs = {
    'cloudflare-named': {
      mcpUrl: 'https://mcp.yourdomain.com',
      mcpPath: '/mcp',
      cfConfigPath: '',
      listenHost: '127.0.0.1',
      listenPort: 3000,
      funnelPort: 443,
      tunnelId: '',
      tunnelApiKey: '',
      binaryPath: '',
      sslCertPath: '',
      sslKeyPath: ''
    },
    'cloudflare-quick': {
      mcpUrl: 'https://mcp.yourdomain.com',
      mcpPath: '/mcp',
      cfConfigPath: '',
      listenHost: '127.0.0.1',
      listenPort: 3000,
      funnelPort: 443,
      tunnelId: '',
      tunnelApiKey: '',
      binaryPath: '',
      sslCertPath: '',
      sslKeyPath: ''
    },
    'tailscale-funnel': {
      mcpUrl: '',
      mcpPath: '/mcp',
      cfConfigPath: '',
      listenHost: '127.0.0.1',
      listenPort: 3000,
      funnelPort: 443,
      tunnelId: '',
      tunnelApiKey: '',
      binaryPath: '',
      sslCertPath: '',
      sslKeyPath: ''
    },
    openai: {
      mcpUrl: 'OpenAI Secure Tunnel (Auth: None)',
      mcpPath: '/mcp',
      cfConfigPath: '',
      listenHost: '127.0.0.1',
      listenPort: 3000,
      funnelPort: 443,
      tunnelId: '',
      tunnelApiKey: '',
      binaryPath: '',
      sslCertPath: '',
      sslKeyPath: ''
    },
    custom: {
      mcpUrl: 'https://mcp.yourdomain.com',
      mcpPath: '/mcp',
      cfConfigPath: '',
      listenHost: '127.0.0.1',
      listenPort: 3000,
      funnelPort: 443,
      tunnelId: '',
      tunnelApiKey: '',
      binaryPath: '',
      sslCertPath: '',
      sslKeyPath: ''
    }
  };

  const stubConfig = {
    tunnelMode: 'cloudflare-named',
    autoConnect: true,
    debugMode: false,
    language: 'en',
    appearance: 'dark',
    mcpInstructions: '',
    mcpInstructionDefaults: { basic: '', pi: '' },
    defaultCapabilitiesEnabled: true,
    defaultTools: ['read_file', 'write_file', 'execute_shell', 'list_skills', 'read_skill'],
    defaultCapabilitiesCatalog: [
      { name: 'read_file', description: 'Read a UTF-8 file inside Aura Filesystem Root.' },
      { name: 'write_file', description: 'Create or overwrite a UTF-8 file inside Aura Filesystem Root.' },
      { name: 'execute_shell', description: 'Execute a shell command under Aura Shell Policy.' },
      { name: 'list_skills', description: 'List reusable Skills available to Aura.' },
      { name: 'read_skill', description: 'Read SKILL.md or another file inside a selected Skill.' }
    ],
    piEnabled: false,
    piCodemodeMode: 'hybrid',
    piBinaryPath: '',
    piTools: [],
    piMergeSubMcps: true,
    piDisabledMcpServers: [],
    clientAutoApprove: true,
    fsRoot: '~/',
    environmentPath: '',
    shellPolicy: 'unrestricted',
    shellAllowlist: [],
    shellDenylist: [],
    tokenValidity: '24h',
    adminSecretConfigured: false,
    adminSecretNeedsReset: false,
    oauthClientId: '',
    oauthClientSecretConfigured: false
  };

  let stubRunning = false;
  const noopUnsub = () => () => {};

  const effectiveStubConfig = mode => {
    const activeMode = stubProviderConfigs[mode] ? mode : stubConfig.tunnelMode;
    return {
      ...stubConfig,
      tunnelMode: activeMode,
      ...stubProviderConfigs[activeMode]
    };
  };

  root.api = {
    saveSecret: async secret => {
      if (!secret) return false;
      stubConfig.adminSecretConfigured = true;
      stubConfig.adminSecretNeedsReset = false;
      return true;
    },
    getConfig: async mode => effectiveStubConfig(mode),
    getPiCapabilities: async () => ({
      available: false,
      version: null,
      tools: [],
      mcpServers: [],
      error: 'Tauri runtime unavailable'
    }),
    reloadPiWorker: async () => ({
      available: false,
      version: null,
      tools: [],
      mcpServers: [],
      error: 'Tauri runtime unavailable'
    }),
    getCfHostnames: async customPath => ({ path: customPath || '', exists: false, hostnames: [], error: null }),
    getListenAddresses: async () => ([
      { name: 'Loopback only', address: '127.0.0.1', family: 'IPv4', internal: true },
      { name: 'All network interfaces', address: '0.0.0.0', family: 'IPv4', internal: false }
    ]),
    discoverCfConfigs: async () => [],
    getServiceState: async () => stubRunning,
    toggleServiceState: async connect => {
      stubRunning = !!connect;
      return stubRunning;
    },
    startService: async () => {
      stubRunning = true;
      return true;
    },
    stopService: async () => {
      stubRunning = false;
      return false;
    },
    saveConfig: async cfg => {
      if (cfg && typeof cfg === 'object') {
        const mode = stubProviderConfigs[cfg.tunnelMode] ? cfg.tunnelMode : stubConfig.tunnelMode;
        const providerKeys = ['mcpUrl', 'mcpPath', 'cfConfigPath', 'listenHost', 'listenPort', 'funnelPort', 'tunnelId', 'tunnelApiKey', 'binaryPath', 'sslCertPath', 'sslKeyPath'];
        for (const [k, v] of Object.entries(cfg)) {
          if (k === 'oauthClientSecret') {
            if (v) stubConfig.oauthClientSecretConfigured = true;
          } else if (k === 'clearOauthClientSecret') {
            if (v) stubConfig.oauthClientSecretConfigured = false;
          } else if (providerKeys.includes(k)) {
            stubProviderConfigs[mode][k] = v;
          } else {
            stubConfig[k] = v;
          }
        }
      }
      return effectiveStubConfig(cfg?.tunnelMode);
    },
    saveProviderConfig: async (mode, updates) => {
      if (stubProviderConfigs[mode] && updates && typeof updates === 'object') {
        Object.assign(stubProviderConfigs[mode], updates);
      }
      return true;
    },
    regenerateMcpPath: async mode => {
      const target = mode || stubConfig.tunnelMode || 'cloudflare-named';
      const rand = () => Math.random().toString(16).slice(2).padEnd(8, '0').slice(0, 8);
      const nextPath = `/${rand()}/mcp`;
      if (stubProviderConfigs[target]) {
        stubProviderConfigs[target].mcpPath = nextPath;
      }
      return effectiveStubConfig(target);
    },
    getTokens: async () => [],
    getActiveTokens: async () => [],
    getAppVersion: async () => '1.2.0',
    logRuntime: async () => {},
    getRecentLogs: async () => ({ mcpLogs: [], tunnelLogs: [], appRuntimeLogs: [], httpLogs: [] }),
    clearLogs: async () => ({ ok: true }),
    clearRecentLogs: async () => ({ ok: true }),
    revokeToken: async () => true,
    restartTunnel: async () => stubRunning,
    openExternal: async url => {
      if (typeof root.open === 'function' && /^https?:\/\//i.test(String(url || ''))) {
        root.open(url, '_blank', 'noopener,noreferrer');
      }
    },
    pickCfConfig: async () => null,
    inspectCfConfig: async path => ({ path: path || '', exists: false, hostnames: [], error: null }),
    discoverTunnelBinaries: async () => [],
    inspectTailscaleStatus: async () => ({
      installed: false,
      binaryPath: null,
      backendState: null,
      dnsName: null,
      url: null,
      error: 'Tauri runtime unavailable'
    }),
    discoverAcmeCerts: async () => [],
    pickCertFile: async () => null,
    pickKeyFile: async () => null,
    pickFolder: async () => null,
    validateSslFiles: async () => ({ valid: false, error: 'Tauri runtime unavailable' }),
    getSafetyState: async () => ({
      killSwitch: false,
      securityProfile: stubConfig.securityProfile || 'standard',
      readOnly: (stubConfig.securityProfile || 'standard') === 'readonly'
    }),
    setKillSwitch: async engaged => ({
      killSwitch: Boolean(engaged),
      securityProfile: stubConfig.securityProfile || 'standard',
      readOnly: (stubConfig.securityProfile || 'standard') === 'readonly'
    }),
    setSecurityProfile: async profile => {
      stubConfig.securityProfile = profile || 'standard';
      return {
        killSwitch: false,
        securityProfile: stubConfig.securityProfile,
        readOnly: stubConfig.securityProfile === 'readonly'
      };
    },
    generatePairingCode: async () => ({
      code: 'AURA-2468',
      expiresAt: Date.now() + 120000,
      ttlSeconds: 120
    }),
    listCheckpoints: async () => [],
    restoreCheckpoint: async () => { throw new Error('Tauri runtime unavailable'); },
    clearCheckpoints: async () => true,
    runDoctor: async () => ({
      generatedAt: Date.now(),
      overallStatus: 'ok',
      checks: [{ id: 'preview', title: 'Preview Mode', status: 'ok', detail: 'Running outside Tauri.' }]
    }),
    onUrlUpdated: noopUnsub,
    onServiceStateChanged: noopUnsub,
    onSafetyStateChanged: noopUnsub,
    onMcpLog: noopUnsub,
    onHttpLog: noopUnsub,
    onTunnelLog: noopUnsub,
    onRuntimeLog: noopUnsub
  };
})();
