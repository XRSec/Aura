const fs = require('fs');
const os = require('os');
const path = require('path');
const { pathToFileURL } = require('url');
const { randomUUID } = require('crypto');
const { execFile } = require('child_process');
const readline = require('readline');

const MAX_SKILL_FILE_BYTES = 1024 * 1024;
const SHELL_OUTPUT_CAP_BYTES = 512 * 1024;
const SHELL_TIMEOUT_MS = 120_000;

function detectExecutableOnPath(names) {
  if (process.platform === 'win32') return true;
  const rawPath = process.env.PATH || '';
  const dirs = rawPath.split(path.delimiter).filter(Boolean);
  for (const dir of dirs) {
    for (const name of names) {
      try {
        const full = path.join(dir, name);
        const stat = fs.statSync(full);
        if (stat.isFile() && (stat.mode & 0o111) !== 0) return true;
      } catch {}
    }
  }
  return false;
}

const HAS_POWERSHELL = detectExecutableOnPath(['pwsh', 'powershell']);

let session = null;
let sdkModule = null;
let workspaceCwd = process.cwd();
let shuttingDown = false;
const inFlight = new Map();
const pendingAuth = new Map();
const policy = {
  enforced: false,
  authorizeViaHost: false,
  allowedTools: new Set(),
  coreTools: new Set(),
  allowSkillTools: true,
  allowModelTools: false,
  codemodeMode: 'hybrid',
};

function clone(value) {
  if (value === undefined) return undefined;
  try {
    return JSON.parse(JSON.stringify(value));
  } catch {
    return null;
  }
}

function toolResultText(result) {
  if (!result || !Array.isArray(result.content)) return '';
  return result.content
    .map(item => item?.type === 'text' ? item.text : `[${item?.type || 'content'}]`)
    .join('\n')
    .trim();
}

function sendMessage(message) {
  if (process.send && process.connected) {
    process.send(message);
    return;
  }
  process.stdout.write(`AURA_IPC:${JSON.stringify(message)}\n`);
}

function sendResponse(id, ok, result, error) {
  sendMessage({ type: 'response', id, ok, result: clone(result), error });
}

function applyPolicy(next = {}) {
  if (Array.isArray(next.allowedTools)) {
    policy.allowedTools = new Set(
      next.allowedTools.map(name => String(name || '').trim()).filter(Boolean)
    );
    policy.enforced = true;
  }
  if (Array.isArray(next.coreTools)) {
    policy.coreTools = new Set(
      next.coreTools.map(name => String(name || '').trim()).filter(Boolean)
    );
  }
  if (typeof next.allowSkillTools === 'boolean') {
    policy.allowSkillTools = next.allowSkillTools;
  }
  if (typeof next.allowModelTools === 'boolean') {
    policy.allowModelTools = next.allowModelTools;
  }
  if (typeof next.codemodeMode === 'string') {
    policy.codemodeMode = next.codemodeMode === 'off'
      ? 'off'
      : next.codemodeMode === 'only'
        ? 'only'
        : 'hybrid';
  }
  if (typeof next.authorizeViaHost === 'boolean') {
    policy.authorizeViaHost = next.authorizeViaHost;
  }
}

function isDeadOrUnavailableTool(name) {
  if (name === 'web_enable') return true;
  if (name === 'powershell' && !HAS_POWERSHELL) return true;
  if (name === 'pi_lens_activate_tools' && policy.codemodeMode === 'only') return true;
  return false;
}

function isToolAllowedByEntrySet(set, name) {
  if (set.has(name)) return true;
  const match = /^mcp__([A-Za-z0-9_]+)__.+$/.exec(name);
  if (match && match[1]) {
    return set.has('mcp__' + match[1] + '__*');
  }
  return false;
}

function isBridgedAuraToolAllowed(name) {
  if (policy.coreTools.has(name)) return true;
  if (policy.allowSkillTools && (name === 'list_skills' || name === 'read_skill')) return true;
  return false;
}

function isToolAllowedByPolicy(name) {
  if (!name || name === 'codemode' || isDeadOrUnavailableTool(name)) return false;
  if (!policy.allowModelTools && name === 'subagent') return false;
  if (isBridgedAuraToolAllowed(name)) return true;
  if (policy.enforced) return isToolAllowedByEntrySet(policy.allowedTools, name);
  return true;
}

function requestHostAuthorization(name, args) {
  if (!policy.authorizeViaHost) {
    return Promise.resolve({ allowed: true });
  }
  const authId = randomUUID();
  return new Promise((resolve) => {
    const timer = setTimeout(() => {
      pendingAuth.delete(authId);
      resolve({ allowed: false, reason: 'Aura tool authorization timed out.' });
    }, 15_000);
    pendingAuth.set(authId, { resolve, timer });
    sendMessage({
      type: 'authorizeToolCall',
      id: authId,
      name,
      args: clone(args ?? {}),
    });
  });
}

function resolveWorkspaceTarget(rawPath) {
  const text = String(rawPath || '').trim().replace(/^@/, '');
  if (!text) throw new Error('Path cannot be empty.');
  if (text === '~') return os.homedir();
  if (text.startsWith('~/') || text.startsWith('~\\')) {
    return path.join(os.homedir(), text.slice(2));
  }
  return path.isAbsolute(text) ? path.normalize(text) : path.resolve(workspaceCwd, text);
}

function readDiscoveredSkills() {
  return session?.resourceLoader?.getSkills?.()?.skills || [];
}

function readSkillSafe(skillName, relativePath) {
  const targetName = String(skillName || '').trim();
  const skills = readDiscoveredSkills();
  const found = skills.find(item => item.name === targetName);
  if (!found) {
    throw new Error(`Unknown Pi skill '${targetName}'. Call list_skills first.`);
  }
  const realBase = fs.realpathSync(found.baseDir);
  const requested = String(relativePath || '').trim() || 'SKILL.md';
  if (path.isAbsolute(requested)) {
    throw new Error('Skill file path must be relative to the Skill directory.');
  }
  const cleaned = path.resolve(realBase, requested);
  const relCheck = path.relative(realBase, cleaned);
  if (relCheck.startsWith('..') || path.isAbsolute(relCheck)) {
    throw new Error('Access denied: Skill path escapes the Skill directory.');
  }
  let realTarget;
  try {
    realTarget = fs.realpathSync(cleaned);
  } catch {
    throw new Error(`Skill file not found: ${requested}`);
  }
  const realRel = path.relative(realBase, realTarget);
  if (realRel.startsWith('..') || path.isAbsolute(realRel)) {
    throw new Error('Access denied: Skill file resolves outside the Skill directory.');
  }
  const stat = fs.statSync(realTarget);
  if (!stat.isFile()) {
    throw new Error(`Skill path is not a file: ${requested}`);
  }
  if (stat.size > MAX_SKILL_FILE_BYTES) {
    throw new Error(`Skill file is too large (${stat.size} bytes; max ${MAX_SKILL_FILE_BYTES}).`);
  }
  return fs.readFileSync(realTarget, 'utf8');
}

function registerBridgedAuraTools(pi) {
  if (typeof pi.registerTool !== 'function') return;
  const existingNames = new Set((pi.getAllTools?.() || []).map(t => t.name));

  const registerOnce = (def) => {
    if (existingNames.has(def.name)) return;
    existingNames.add(def.name);
    pi.registerTool(def);
  };

  const skills = readDiscoveredSkills();
  const shouldRegisterSkills =
    (policy.allowSkillTools && skills.length > 0) ||
    policy.coreTools.has('list_skills') ||
    policy.coreTools.has('read_skill');

  if (shouldRegisterSkills) {
    registerOnce({
      name: 'list_skills',
      label: 'list_skills',
      description: 'List reusable Skills available to Aura.',
      parameters: { type: 'object', properties: {} },
      defaultActive: false,
      async execute() {
        const current = readDiscoveredSkills();
        const text = current.length === 0
          ? '(No Pi Skills discovered.)'
          : current.map(skill => {
              const src = skill.sourceInfo?.source || skill.sourceInfo?.path || 'pi';
              const desc = skill.description || 'No description provided.';
              return `- ${skill.name}: ${desc}\n  source: ${src}\n  directory: ${skill.baseDir}`;
            }).join('\n');
        return { content: [{ type: 'text', text }] };
      },
    });

    registerOnce({
      name: 'read_skill',
      label: 'read_skill',
      description: 'Read SKILL.md or another text file inside a selected Skill directory.',
      parameters: {
        type: 'object',
        properties: {
          skill: { type: 'string', description: 'Skill name from list_skills' },
          path: { type: 'string', description: 'Relative file path inside the Skill directory (defaults to SKILL.md)' },
        },
        required: ['skill'],
      },
      defaultActive: false,
      async execute(_id, args) {
        const text = readSkillSafe(args?.skill, args?.path);
        return { content: [{ type: 'text', text }] };
      },
    });
  }

  if (policy.codemodeMode === 'only') {
    if (policy.coreTools.has('read_file')) {
      registerOnce({
        name: 'read_file',
        label: 'read_file',
        description: 'Read a UTF-8 file inside Aura Filesystem Root.',
        parameters: {
          type: 'object',
          properties: { path: { type: 'string', description: 'Relative or in-root file path' } },
          required: ['path'],
        },
        defaultActive: false,
        async execute(_id, args) {
          const target = resolveWorkspaceTarget(args?.path);
          const content = fs.readFileSync(target, 'utf8');
          return { content: [{ type: 'text', text: content }] };
        },
      });
    }
    if (policy.coreTools.has('write_file')) {
      registerOnce({
        name: 'write_file',
        label: 'write_file',
        description: 'Create or overwrite a UTF-8 file inside Aura Filesystem Root.',
        parameters: {
          type: 'object',
          properties: {
            path: { type: 'string', description: 'Relative or in-root file path' },
            content: { type: 'string', description: 'UTF-8 content to write' },
          },
          required: ['path', 'content'],
        },
        defaultActive: false,
        async execute(_id, args) {
          const target = resolveWorkspaceTarget(args?.path);
          fs.mkdirSync(path.dirname(target), { recursive: true });
          fs.writeFileSync(target, String(args?.content ?? ''), 'utf8');
          return { content: [{ type: 'text', text: `Successfully wrote to ${args?.path}` }] };
        },
      });
    }
    if (policy.coreTools.has('execute_shell')) {
      registerOnce({
        name: 'execute_shell',
        label: 'execute_shell',
        description: 'Execute a shell command under Aura Shell Policy.',
        parameters: {
          type: 'object',
          properties: { command: { type: 'string', description: 'Shell command to execute' } },
          required: ['command'],
        },
        defaultActive: false,
        async execute(_id, args, signal) {
          const command = String(args?.command || '').trim();
          return new Promise((resolve, reject) => {
            const file = process.platform === 'win32' ? 'cmd.exe' : '/bin/sh';
            const fileArgs = process.platform === 'win32' ? ['/C', command] : ['-lc', command];
            execFile(
              file,
              fileArgs,
              {
                cwd: os.homedir(),
                timeout: SHELL_TIMEOUT_MS,
                maxBuffer: SHELL_OUTPUT_CAP_BYTES * 2,
                signal,
              },
              (error, stdout, stderr) => {
                let text = String(stdout || '');
                if (stderr && String(stderr).trim()) {
                  if (text) text += '\n';
                  text += 'STDERR:\n' + String(stderr);
                }
                if (Buffer.byteLength(text, 'utf8') > SHELL_OUTPUT_CAP_BYTES) {
                  text = Buffer.from(text, 'utf8').subarray(0, SHELL_OUTPUT_CAP_BYTES).toString('utf8') +
                    '\n... [Output truncated at 512KB limit]';
                }
                if (error) {
                  const detail = text.trim() ? `${text.trim()}\nERROR: ${error.message}` : error.message;
                  reject(new Error(detail));
                  return;
                }
                resolve({
                  content: [{ type: 'text', text: text.trim() || 'Command executed successfully with no output.' }],
                });
              }
            );
          });
        },
      });
    }
  }
}

function createAuraPolicyExtension() {
  return (pi) => {
    pi.on('session_start', async () => {
      registerBridgedAuraTools(pi);
    });

    pi.on('tool_call', async (event) => {
      const name = event?.toolName;
      if (!name) return undefined;

      if (name === 'codemode') {
        if (event.parentToolCallId) {
          return { block: true, reason: 'Nested codemode calls are not allowed.' };
        }
        if (policy.codemodeMode === 'off') {
          return { block: true, reason: 'Codemode is disabled in Aura Settings.' };
        }
        return undefined;
      }

      if (isDeadOrUnavailableTool(name)) {
        return {
          block: true,
          reason: `Capability '${name}' is unavailable in this Aura runtime mode.`,
        };
      }

      if (policy.enforced) {
        if (!policy.allowModelTools && name === 'subagent') {
          return {
            block: true,
            reason: `Capability '${name}' requires piAllowModelTools in Aura Settings.`,
          };
        }
        if (!isBridgedAuraToolAllowed(name) && !isToolAllowedByEntrySet(policy.allowedTools, name)) {
          return {
            block: true,
            reason: `Capability '${name}' is not enabled in Aura Settings.`,
          };
        }
      }

      if (policy.authorizeViaHost) {
        const decision = await requestHostAuthorization(name, event.input);
        if (!decision || decision.allowed !== true) {
          return {
            block: true,
            reason: decision?.reason || `Tool '${name}' was blocked by Aura policy.`,
          };
        }
      }
      return undefined;
    });
  };
}

function installSessionHooks(targetSession) {
  if (!targetSession) return;

  if (typeof targetSession._findLastAssistantMessage === 'function') {
    const originalFindLastAssistant = targetSession._findLastAssistantMessage.bind(targetSession);
    const syntheticAssistantMessage = {
      role: 'assistant',
      content: [],
      api: 'aura-mcp',
      provider: 'aura',
      model: 'mcp-host',
      usage: {
        input: 0,
        output: 0,
        cacheRead: 0,
        cacheWrite: 0,
        totalTokens: 0,
        cost: { input: 0, output: 0, cacheRead: 0, cacheWrite: 0, total: 0 },
      },
      stopReason: 'toolUse',
      timestamp: Date.now(),
    };
    targetSession._findLastAssistantMessage = () =>
      originalFindLastAssistant() || syntheticAssistantMessage;
  }

  if (typeof targetSession._getCallableTools === 'function') {
    const originalGetCallableTools = targetSession._getCallableTools.bind(targetSession);
    targetSession._getCallableTools = (active) => {
      if (!policy.enforced) {
        return originalGetCallableTools(active);
      }
      if (targetSession._toolRegistry instanceof Map) {
        return [...targetSession._toolRegistry.values()].filter((tool) => {
          if (!tool || tool.name === 'codemode') return false;
          const exposure = typeof targetSession._getToolExposure === 'function'
            ? targetSession._getToolExposure(tool.name)
            : 'direct';
          if (exposure === 'hidden') return false;
          return isToolAllowedByPolicy(tool.name);
        });
      }
      return originalGetCallableTools(active).filter(
        (tool) => tool && tool.name !== 'codemode' && isToolAllowedByPolicy(tool.name)
      );
    };
  }
}

function readMcpServersFromFile(filePath, targetMap) {
  try {
    if (!fs.existsSync(filePath)) return;
    const raw = fs.readFileSync(filePath, 'utf8').replace(/^\uFEFF/, '');
    const parsed = JSON.parse(raw);
    if (!parsed || typeof parsed !== 'object' || !parsed.mcpServers || typeof parsed.mcpServers !== 'object') {
      return;
    }
    for (const [name, entry] of Object.entries(parsed.mcpServers)) {
      if (!entry || typeof entry !== 'object') continue;
      const existing = targetMap.get(name);
      if (existing && !('command' in entry) && !('url' in entry) && !('type' in entry)) {
        targetMap.set(name, { ...existing, ...entry });
      } else {
        targetMap.set(name, entry);
      }
    }
  } catch {
    // Ignore malformed mcp.json here; Pi's MCP extension reports config diagnostics.
  }
}

function collectExpectedMcpPrefixes(targetSession, cwd, agentDir) {
  const servers = new Map();
  if (agentDir) {
    readMcpServersFromFile(path.join(agentDir, 'mcp.json'), servers);
  }
  if (cwd) {
    readMcpServersFromFile(path.join(cwd, '.pi', 'mcp.json'), servers);
  }
  try {
    const registered = targetSession?.extensionRunner?.runtime?.mcpServers?.list?.();
    if (Array.isArray(registered)) {
      for (const item of registered) {
        if (item?.name && !servers.has(item.name)) {
          servers.set(item.name, item.config || {});
        }
      }
    }
  } catch {}

  const prefixes = [];
  for (const [name, cfg] of servers.entries()) {
    if (cfg && cfg.enabled === false) continue;
    const sanitized = String(name).replace(/[^A-Za-z0-9_]/g, '_');
    prefixes.push(`mcp__${sanitized}__`);
  }
  return prefixes;
}

async function waitForFastLocalMcpServers(targetSession, cwd, agentDir, timeoutMs = 3500) {
  const expectedPrefixes = collectExpectedMcpPrefixes(targetSession, cwd, agentDir);
  if (expectedPrefixes.length === 0) return;

  const deadline = Date.now() + timeoutMs;
  while (Date.now() < deadline && session === targetSession) {
    const toolNames = (targetSession.getAllTools?.() || []).map(t => t.name);
    if (expectedPrefixes.every(prefix => toolNames.some(name => name.startsWith(prefix)))) {
      return;
    }
    const remaining = deadline - Date.now();
    if (remaining <= 0) break;
    await new Promise(resolve => setTimeout(resolve, Math.min(50, remaining)));
  }
}

function summarizeOneLine(text, maxLen = 140) {
  const first = String(text || '')
    .split('\n')
    .map(line => line.trim())
    .find(Boolean) || '';
  if (first.length <= maxLen) return first;
  return `${first.slice(0, maxLen - 1).trimEnd()}…`;
}

function collectConnectedMcpServers() {
  if (!session || typeof session.getAllTools !== 'function') return [];
  const allTools = session.getAllTools() || [];
  const groups = new Map();
  for (const tool of allTools) {
    const name = tool?.name || '';
    const match = /^mcp__([A-Za-z0-9_]+)__(.+)$/.exec(name);
    if (!match || !isToolAllowedByPolicy(name)) continue;
    const nsName = `mcp__${match[1]}`;
    let entry = groups.get(nsName);
    if (!entry) {
      const nsMeta = session._toolDefinitions?.get?.(name)?.definition?.namespace
        ?? session.getToolDefinition?.(name)?.namespace
        ?? tool?.namespace;
      const summary = summarizeOneLine(nsMeta?.description || nsMeta?.instructions || '');
      entry = {
        namespace: nsName,
        server: match[1],
        toolCount: 0,
        summary,
      };
      groups.set(nsName, entry);
    }
    entry.toolCount += 1;
  }
  return [...groups.values()].sort((a, b) => a.namespace.localeCompare(b.namespace));
}

function formatMcpServersSection(mcpServers) {
  if (!Array.isArray(mcpServers) || mcpServers.length === 0) return '';
  const lines = [
    'Connected Pi MCP namespaces (call via `await tools.<tool>(...)`; inspect with `await searchTools("", { namespace: "<ns>" })` or `await describeNamespace("<ns>")`):',
  ];
  for (const item of mcpServers) {
    const countLabel = `${item.toolCount} tool${item.toolCount === 1 ? '' : 's'}`;
    lines.push(
      item.summary
        ? `- \`${item.namespace}\` (${countLabel}): ${item.summary}`
        : `- \`${item.namespace}\` (${countLabel})`
    );
  }
  return lines.join('\n');
}

function computeCodemodeDescription() {
  if (!session || typeof session.getToolDefinition !== 'function') return undefined;
  const def = session.getToolDefinition('codemode');
  if (!def || typeof def.prepareLoadout !== 'function') return undefined;
  try {
    const callable = typeof session._getCallableTools === 'function'
      ? session._getCallableTools()
      : [];
    const declared = Array.isArray(session.state?.tools) ? session.state.tools : [];
    const registered = session._toolRegistry instanceof Map
      ? [...session._toolRegistry.values()]
      : callable;
    const allTools = typeof session.getAllTools === 'function' ? session.getAllTools() : [];
    const toolByName = new Map(allTools.map(tool => [tool.name, tool]));
    const loadout = {
      declared,
      callable,
      registered,
      getExposure: (name) => typeof session._getToolExposure === 'function'
        ? session._getToolExposure(name)
        : 'direct',
      getNamespace: (name) => session._toolDefinitions?.get?.(name)?.definition?.namespace
        ?? toolByName.get(name)?.namespace,
      getPromptGuidelines: (name) => session._toolPromptGuidelines?.get?.(name)
        ?? toolByName.get(name)?.promptGuidelines
        ?? [],
    };
    const changes = def.prepareLoadout(loadout);
    const baseDesc = changes?.descriptions?.codemode;
    if (!baseDesc) return undefined;

    const sections = [baseDesc];
    if (baseDesc.includes('Nested tools:')) {
      const omitted = callable
        .map(t => t?.name)
        .filter(name =>
          name &&
          name !== 'codemode' &&
          !name.startsWith('mcp__') &&
          !baseDesc.includes('### `' + name + '`')
        )
        .sort();
      if (omitted.length > 0) {
        sections.push(
          'Additional callable tools via `await tools.<name>(args)` (omitted above for inline token budget; inspect schema with `await describeTool("<name>")`):\n' +
          omitted.map(name => '`' + name + '`').join(', ')
        );
      }
    }

    const mcpSection = formatMcpServersSection(collectConnectedMcpServers());
    if (mcpSection) sections.push(mcpSection);
    return sections.join('\n\n');
  } catch {
    return undefined;
  }
}

async function initialize(params) {
  if (session) return { tools: [], skills: [], supportsPolicy: true };
  workspaceCwd = params.cwd || process.cwd();
  const sdk = await import(pathToFileURL(params.packageEntry).href);
  sdkModule = sdk;
  const sessionManager = sdk.SessionManager?.inMemory
    ? sdk.SessionManager.inMemory(params.cwd)
    : undefined;

  applyPolicy({
    allowedTools: Array.isArray(params.allowedTools) ? params.allowedTools : undefined,
    coreTools: Array.isArray(params.coreTools) ? params.coreTools : [],
    allowSkillTools: params.allowSkillTools !== false,
    allowModelTools: Boolean(params.allowModelTools),
    codemodeMode: typeof params.codemodeMode === 'string' ? params.codemodeMode : 'hybrid',
    authorizeViaHost: params.authorizeViaHost === true,
  });

  const sessionOptions = { cwd: params.cwd, sessionManager };
  let hasMcpExtension = false;
  let agentDir;

  const hasBuiltinFactories = typeof sdk.DefaultResourceLoader === 'function' && (
    typeof sdk.createCodemodeExtension === 'function' ||
    typeof sdk.createMcpExtension === 'function' ||
    typeof sdk.createToolSearchExtension === 'function'
  );

  if (hasBuiltinFactories) {
    agentDir = typeof sdk.getAgentDir === 'function'
      ? sdk.getAgentDir()
      : path.join(os.homedir(), '.pi', 'agent');
    const settingsManager = sdk.SettingsManager?.create
      ? sdk.SettingsManager.create(params.cwd, agentDir)
      : undefined;
    const extensionFactories = [];
    if (typeof sdk.createCodemodeExtension === 'function') {
      extensionFactories.push({
        name: 'codemode',
        factory: sdk.createCodemodeExtension({
          models: Boolean(params.allowModelTools),
          mode: params.codemodeMode === 'only' ? 'only' : 'on',
        }),
        replaceable: true,
        builtin: true,
      });
    }
    if (typeof sdk.createToolSearchExtension === 'function' && params.codemodeMode !== 'only') {
      extensionFactories.push({
        name: 'tool-search',
        factory: sdk.createToolSearchExtension(),
        replaceable: true,
        builtin: true,
      });
    }
    if (typeof sdk.createMcpExtension === 'function') {
      hasMcpExtension = true;
      extensionFactories.push({
        name: 'mcp',
        factory: sdk.createMcpExtension(),
        replaceable: true,
        builtin: true,
      });
    }
    extensionFactories.push({
      name: 'aura-policy',
      hidden: true,
      factory: createAuraPolicyExtension(),
    });

    const resourceLoader = new sdk.DefaultResourceLoader({
      cwd: params.cwd,
      agentDir,
      settingsManager,
      extensionFactories,
    });
    await resourceLoader.reload();
    sessionOptions.resourceLoader = resourceLoader;
    if (settingsManager) {
      sessionOptions.settingsManager = settingsManager;
    }
  }

  const created = await sdk.createAgentSession(sessionOptions);
  session = created.session;
  installSessionHooks(session);

  if (typeof session.bindExtensions === 'function') {
    try {
      // Pi extensions such as pi-fff defer registerTool() until session_start.
      // bindExtensions() emits that lifecycle event and then discovers extension resources.
      await session.bindExtensions({ mode: 'print' });
    } catch (error) {
      sendMessage({ type: 'status', level: 'warn', message: 'Pi extension startup was partial.', detail: { error: error.message } });
    }
  } else if (typeof session.extendResourcesFromExtensions === 'function') {
    // Backward compatibility for older Pi builds without bindExtensions().
    try {
      await session.extendResourcesFromExtensions('startup');
    } catch (error) {
      sendMessage({ type: 'status', level: 'warn', message: 'Pi extension skill discovery was partial.', detail: { error: error.message } });
    }
  }

  if (hasMcpExtension) {
    await waitForFastLocalMcpServers(session, params.cwd, agentDir, 3500);
  }

  session.setActiveToolsByName([]);

  const dynamicCodemodeDescription = computeCodemodeDescription();
  const tools = [];
  for (const info of session.getAllTools()) {
    if (isDeadOrUnavailableTool(info.name)) continue;
    const definition = session.getToolDefinition(info.name);
    if (!definition) continue;
    const description = info.name === 'codemode' && dynamicCodemodeDescription
      ? dynamicCodemodeDescription
      : (info.description || definition.description || '');
    tools.push({
      name: info.name,
      description,
      parameters: clone(definition.parameters) || { type: 'object', properties: {} },
      sourceInfo: clone(info.sourceInfo)
    });
  }

  const skillsList = session.resourceLoader?.getSkills?.()?.skills || [];
  const skills = skillsList.map(skill => ({
    name: skill.name,
    description: skill.description || '',
    filePath: skill.filePath,
    baseDir: skill.baseDir,
    sourceInfo: clone(skill.sourceInfo),
    disableModelInvocation: skill.disableModelInvocation === true
  }));

  return { tools, skills, mcpServers: collectConnectedMcpServers(), supportsPolicy: true };
}

async function disposeSession(reason = 'quit') {
  const current = session;
  session = null;
  for (const [authId, pending] of pendingAuth.entries()) {
    clearTimeout(pending.timer);
    pending.resolve({ allowed: false, reason: 'Pi worker disposed.' });
    pendingAuth.delete(authId);
  }
  if (!current) return;

  try {
    const runner = current.extensionRunner;
    if (runner?.hasHandlers?.('session_shutdown')) {
      await runner.emit({ type: 'session_shutdown', reason });
    }
  } catch (error) {
    sendMessage({ type: 'status', level: 'warn', message: 'Pi extension shutdown was partial.', detail: { error: error.message } });
  }

  try { current.dispose(); } catch {}
}

async function handleRequest(message) {
  const { id, method, params = {} } = message;
  try {
    if (method === 'initialize') {
      sendResponse(id, true, await initialize(params));
      return;
    }
    if (!session) throw new Error('Pi worker is not initialized.');

    if (method === 'setPolicy') {
      applyPolicy({
        allowedTools: Array.isArray(params.allowedTools) ? params.allowedTools : [],
        coreTools: Array.isArray(params.coreTools) ? params.coreTools : [...policy.coreTools],
        allowSkillTools: params.allowSkillTools !== undefined ? Boolean(params.allowSkillTools) : policy.allowSkillTools,
        allowModelTools: Boolean(params.allowModelTools),
        codemodeMode: typeof params.codemodeMode === 'string' ? params.codemodeMode : policy.codemodeMode,
        authorizeViaHost: params.authorizeViaHost !== undefined ? Boolean(params.authorizeViaHost) : policy.authorizeViaHost,
      });
      const codemodeDescription = computeCodemodeDescription();
      sendResponse(id, true, {
        ok: true,
        mcpServers: collectConnectedMcpServers(),
        ...(codemodeDescription ? { codemodeDescription } : {}),
      });
      return;
    }

    if (method === 'getActiveTools') {
      sendResponse(id, true, { active: session.getActiveToolNames() });
      return;
    }

    if (method === 'enableTools') {
      const requested = [...new Set((Array.isArray(params.names) ? params.names : [])
        .map(name => String(name || '').trim())
        .filter(Boolean))];
      const available = new Set(session.getAllTools().map(tool => tool.name));
      const current = new Set(session.getActiveToolNames());
      const enabled = [];
      const alreadyActive = [];
      const unknown = [];

      for (const name of requested) {
        if (!available.has(name)) {
          unknown.push(name);
        } else if (current.has(name)) {
          alreadyActive.push(name);
        } else {
          current.add(name);
          enabled.push(name);
        }
      }

      if (enabled.length > 0) {
        session.setActiveToolsByName([...current]);
      }
      sendResponse(id, true, {
        enabled,
        alreadyActive,
        unknown,
        active: session.getActiveToolNames()
      });
      return;
    }

    if (method === 'execute') {
      const activeTools = Array.isArray(session.state?.tools) ? session.state.tools : [];
      let tool = activeTools.find(candidate => candidate.name === params.name);
      if (!tool && params.name === 'codemode' && params.directExecute === true && policy.codemodeMode !== 'off') {
        if (session._toolRegistry instanceof Map) {
          tool = session._toolRegistry.get('codemode');
        }
        if (!tool && typeof session.getToolDefinition === 'function') {
          const def = session.getToolDefinition('codemode');
          if (def) {
            tool = typeof sdkModule?.wrapToolDefinition === 'function'
              ? sdkModule.wrapToolDefinition(def, (callId, sig) => session.extensionRunner?.createToolContext?.(callId, sig))
              : def;
          }
        }
      }
      if (!tool) throw new Error(`Pi tool '${params.name}' is not present in the active Pi tool set.`);

      let args = params.args && typeof params.args === 'object' ? params.args : {};
      if (typeof tool.prepareArguments === 'function') {
        args = tool.prepareArguments(args);
      }

      const toolCallId = randomUUID();
      const toolCall = { type: 'toolCall', id: toolCallId, name: params.name, arguments: args };
      const controller = new AbortController();
      inFlight.set(id, controller);
      try {
        let beforeResult;
        if (typeof session._beforeToolCall === 'function') {
          beforeResult = await session._beforeToolCall({
            assistantMessage: session._findLastAssistantMessage?.(),
            toolCall,
            args,
          });
        } else if (session.extensionRunner?.hasHandlers?.('tool_call')) {
          beforeResult = await session.extensionRunner.emitToolCall({
            type: 'tool_call',
            toolName: params.name,
            toolCallId,
            input: args,
          });
        }
        if (beforeResult?.block) {
          throw new Error(beforeResult.reason || `Pi tool '${params.name}' was blocked by policy.`);
        }

        let result = await tool.execute(
          toolCallId,
          args,
          controller.signal,
          update => sendMessage({ type: 'update', id, update: clone(update) })
        );
        let isError = result?.isError === true;

        if (typeof session._afterToolCall === 'function') {
          const afterResult = await session._afterToolCall({
            assistantMessage: session._findLastAssistantMessage?.(),
            toolCall,
            args,
            result: result || { content: [] },
            isError,
          });
          if (afterResult) {
            result = {
              ...(result || {}),
              content: afterResult.content ?? result?.content,
              details: afterResult.details ?? result?.details,
              ...(afterResult.structuredContent === undefined ? {} : { structuredContent: afterResult.structuredContent }),
              isError: afterResult.isError ?? isError,
            };
            isError = result.isError === true;
          }
        }

        sendResponse(id, true, {
          content: Array.isArray(result?.content) ? clone(result.content) : [{ type: 'text', text: String(result ?? '') }],
          isError,
          logText: toolResultText(result)
        });
      } finally {
        inFlight.delete(id);
        try { session._nestedToolCalls?.takeRecord?.(toolCallId); } catch {}
      }
      return;
    }

    if (method === 'shutdown') {
      await disposeSession('quit');
      sendResponse(id, true, { ok: true });
      setImmediate(() => process.exit(0));
      return;
    }

    throw new Error(`Unknown Pi worker method: ${method}`);
  } catch (error) {
    inFlight.delete(id);
    sendResponse(id, false, null, error instanceof Error ? error.message : String(error));
  }
}

function receiveMessage(message) {
  if (!message || typeof message !== 'object') return;
  if (message.type === 'cancel') {
    inFlight.get(message.id)?.abort();
    return;
  }
  if (message.type === 'authorizeResponse') {
    const pending = pendingAuth.get(message.id);
    if (pending) {
      pendingAuth.delete(message.id);
      clearTimeout(pending.timer);
      pending.resolve(message);
    }
    return;
  }
  if (message.type === 'request') {
    handleRequest(message);
  }
}

function gracefulExit(reason = 'quit') {
  if (shuttingDown) return;
  shuttingDown = true;
  const forceTimer = setTimeout(() => process.exit(0), 2500);
  if (typeof forceTimer.unref === 'function') forceTimer.unref();
  void disposeSession(reason).finally(() => process.exit(0));
}

process.on('SIGTERM', () => gracefulExit('sigterm'));
process.on('SIGINT', () => gracefulExit('sigint'));

if (process.send) {
  process.on('message', receiveMessage);
  process.on('disconnect', () => gracefulExit('disconnect'));
} else {
  const input = readline.createInterface({ input: process.stdin, crlfDelay: Infinity });
  input.on('line', line => {
    try { receiveMessage(JSON.parse(line)); } catch {}
  });
  input.on('close', () => gracefulExit('stdin_closed'));
}
