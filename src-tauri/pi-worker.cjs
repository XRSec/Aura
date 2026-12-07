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
const HASHLINE_DIRECT_SUITE = ['read', 'replace', 'replace_match', 'insert', 'write'];
const CLASSIC_DIRECT_SUITE = ['read', 'edit', 'write'];
const CODEMODE_DEFERRED_INLINE_TOOLS = new Set([
  'edit',
  'copy',
  'move',
  'undo_last_change',
  'outline',
  'ast_grep_outline',
  'ast_grep_replace',
  'lsp_navigation',
  'lens_diagnostic_mark',
  'effective_config',
  'project_report',
  'module_report',
  'read_symbol',
  'read_enclosing',
  'list_mcp_resources',
  'list_mcp_resource_templates',
  'read_mcp_resource',
]);

let session = null;
let sdkModule = null;
let workspaceCwd = process.cwd();
let shuttingDown = false;
let activeSyntheticMessage = null;

function createSyntheticAssistantMessage() {
  return {
    id: randomUUID(),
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
}
const inFlight = new Map();
const activeCodemodeSubTools = new Map();
const activeCodemodePaths = new Map();
const pendingAuth = new Map();
const pendingHostCalls = new Map();
const policy = {
  enforced: false,
  authorizeViaHost: false,
  bridgeAuraConfig: true,
  allowedTools: new Set(),
  mergeSubMcps: false,
  disabledMcpServers: new Set(),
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
  if (typeof next.mergeSubMcps === 'boolean') {
    policy.mergeSubMcps = next.mergeSubMcps;
  }
  if (Array.isArray(next.disabledMcpServers)) {
    policy.disabledMcpServers = new Set(
      next.disabledMcpServers
        .map(s => String(s || '').trim().replace(/^mcp__/, ''))
        .filter(Boolean)
    );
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
    policy.codemodeMode = next.codemodeMode === 'only' ? 'only' : 'hybrid';
  }
  if (typeof next.authorizeViaHost === 'boolean') {
    policy.authorizeViaHost = next.authorizeViaHost;
  }
  if (typeof next.bridgeAuraConfig === 'boolean') {
    policy.bridgeAuraConfig = next.bridgeAuraConfig;
  }
}

function isDeadOrUnavailableTool(name) {
  if (name === 'web_enable' || name === 'tool_search' || name === 'pi_lens_activate_tools') return true;
  if (name === 'powershell' && !HAS_POWERSHELL) return true;
  return false;
}

function isMcpToolAllowed(name) {
  const match = /^mcp__([A-Za-z0-9_]+)__.+$/.exec(name);
  if (!match || !match[1]) return false;
  const server = match[1];
  if (policy.disabledMcpServers.has(server)) return false;
  if (policy.mergeSubMcps) return true;
  return policy.allowedTools.has(name) || policy.allowedTools.has('mcp__' + server + '__*');
}

function isToolAllowedByEntrySet(set, name) {
  if (name.startsWith('mcp__')) return isMcpToolAllowed(name);
  return set.has(name);
}

function isBridgedAuraToolAllowed(name) {
  if (policy.coreTools.has(name)) return true;
  if (policy.bridgeAuraConfig !== false && name === 'aura_config') return true;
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

function requestHostToolCall(name, args) {
  const callId = randomUUID();
  return new Promise((resolve) => {
    const timer = setTimeout(() => {
      pendingHostCalls.delete(callId);
      resolve({ ok: false, error: `Host tool call '${name}' timed out.` });
    }, 90_000);
    pendingHostCalls.set(callId, { resolve, timer });
    sendMessage({
      type: 'hostToolCall',
      id: callId,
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

  if (policy.bridgeAuraConfig !== false) {
    registerOnce({
      name: 'aura_config',
      label: 'aura_config',
      description:
        "Inspect, safely update, or hot-reload/restart Aura's own configuration, security guardrails, tunnel settings, and Pi bridge via a progressive-disclosure config tree. Actions: 'tree' (default path '/'), 'get' (path required; secrets redacted), 'set' (path + value, optional dry_run), 'reload' (target: 'pi' [default] | 'config' | 'tunnel' | 'all'), 'restart' (target: 'tunnel' | 'server' | 'all' [default]).",
      parameters: {
        type: 'object',
        properties: {
          action: {
            type: 'string',
            description: "Operation to perform: 'tree', 'get', 'set', 'reload', or 'restart'.",
          },
          path: {
            type: 'string',
            description: "Config tree path (e.g. '/', '/mcp', '/pi/enabled', '/security/fsRoot', '/tunnel'). Optional for 'tree', required for 'get' and 'set'.",
          },
          value: {
            anyOf: [
              { type: 'string' },
              { type: 'boolean' },
              { type: 'number' },
              { type: 'array' },
              { type: 'object' },
            ],
            description: "New value to set when action='set'.",
          },
          dry_run: {
            type: 'boolean',
            description: "Validate without persisting or applying changes when action='set' (default false).",
          },
          target: {
            type: 'string',
            description: "Target for action='reload' ('pi'|'config'|'tunnel'|'all') or action='restart' ('tunnel'|'server'|'all').",
          },
        },
        required: ['action'],
      },
      defaultActive: false,
      async execute(_id, args) {
        const res = await requestHostToolCall('aura_config', args ?? {});
        if (!res || res.ok !== true) {
          throw new Error(res?.error || "Host tool call 'aura_config' failed.");
        }
        const payload = res.result;
        if (payload && typeof payload === 'object' && Array.isArray(payload.content)) {
          return {
            content: payload.content,
            ...(payload.isError === true ? { isError: true } : {}),
          };
        }
        const text = typeof payload === 'string'
          ? payload
          : JSON.stringify(payload ?? {}, null, 2);
        return { content: [{ type: 'text', text }] };
      },
    });
  }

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
                windowsHide: true,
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
        return undefined;
      }

      if (event.parentToolCallId && activeCodemodeSubTools.has(event.parentToolCallId)) {
        const list = activeCodemodeSubTools.get(event.parentToolCallId);
        if (!list.includes(name)) list.push(name);
        const pathsList = activeCodemodePaths.get(event.parentToolCallId);
        const inp = event.input && typeof event.input === "object" ? event.input : null;
        if (pathsList && inp) {
          const rawPath = inp.path || inp.file || inp.filePath || inp.newFilePath || (Array.isArray(inp.paths) ? inp.paths[0] : "");
          if (typeof rawPath === "string" && rawPath.trim() && !pathsList.includes(rawPath.trim())) {
            pathsList.push(rawPath.trim());
          }
        }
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
    targetSession._findLastAssistantMessage = () =>
      originalFindLastAssistant() || activeSyntheticMessage || createSyntheticAssistantMessage();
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

function collectConnectedMcpServers({ includeDisabled = false } = {}) {
  if (!session || typeof session.getAllTools !== 'function') return [];
  const allTools = session.getAllTools() || [];
  const groups = new Map();
  for (const tool of allTools) {
    const name = tool?.name || '';
    const match = /^mcp__([A-Za-z0-9_]+)__(.+)$/.exec(name);
    if (!match) continue;
    const allowed = isToolAllowedByPolicy(name);
    if (!includeDisabled && !allowed) continue;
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
        enabled: allowed,
        summary,
      };
      groups.set(nsName, entry);
    }
    entry.toolCount += 1;
    if (allowed) entry.enabled = true;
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

function applyDefaultActiveToolsForMode() {
  if (!session || typeof session.setActiveToolsByName !== 'function') return [];
  if (policy.codemodeMode === 'hybrid') {
    const available = new Set((session.getAllTools?.() || []).map(t => t.name));
    const canUse = name => available.has(name) && isToolAllowedByPolicy(name);
    const hasHashline = ['replace', 'replace_match', 'insert'].some(canUse);
    const suite = hasHashline ? HASHLINE_DIRECT_SUITE : CLASSIC_DIRECT_SUITE;
    const direct = suite.filter(canUse);
    session.setActiveToolsByName(direct);
    return direct;
  }
  session.setActiveToolsByName([]);
  return [];
}

function filterDirectGuidelines(guidelines) {
  if (!Array.isArray(guidelines)) return [];
  return guidelines.filter(item => {
    const text = String(item || '');
    if (!text.trim()) return false;
    if (text.includes('codemode script')) return false;
    if (text.includes('In batch N (queued)')) return false;
    return true;
  });
}

function sanitizeCodemodeText(text) {
  return String(text || '').replace(
    /Read (?:\/|[A-Za-z]:[\\/])[^\s]+[/\\]docs[/\\]codemode\.md first\./g,
    'Use models.getAvailableOfType(type) to inspect available models.'
  );
}

function computeLoadoutDescriptions() {
  if (!session || typeof session.getToolDefinition !== 'function') return {};
  const def = session.getToolDefinition('codemode');
  if (!def || typeof def.prepareLoadout !== 'function') return {};
  try {
    const callable = typeof session._getCallableTools === 'function'
      ? session._getCallableTools()
      : [];
    const declared = Array.isArray(session.state?.tools) ? session.state.tools : [];
    const declaredNames = new Set(declared.map(t => t.name));
    const registered = session._toolRegistry instanceof Map
      ? [...session._toolRegistry.values()]
      : callable;
    const allTools = typeof session.getAllTools === 'function' ? session.getAllTools() : [];
    const toolByName = new Map(allTools.map(tool => [tool.name, tool]));
    const getGuidelines = (name) => session._toolPromptGuidelines?.get?.(name)
      ?? session._toolDefinitions?.get?.(name)?.definition?.promptGuidelines
      ?? toolByName.get(name)?.promptGuidelines
      ?? [];
    const loadout = {
      declared,
      callable,
      registered,
      getExposure: (name) => {
        const rawExp = typeof session._getToolExposure === 'function'
          ? session._getToolExposure(name)
          : 'direct';
        if (rawExp === 'deferred' || rawExp === 'hidden' || name.startsWith('mcp__')) {
          return rawExp;
        }
        if (CODEMODE_DEFERRED_INLINE_TOOLS.has(name) && !declaredNames.has(name)) {
          return 'deferred';
        }
        if (policy.codemodeMode === 'hybrid' && !declaredNames.has(name)) {
          return 'codemode';
        }
        return rawExp;
      },
      getNamespace: (name) => session._toolDefinitions?.get?.(name)?.definition?.namespace
        ?? toolByName.get(name)?.namespace,
      getPromptGuidelines: getGuidelines,
    };
    const changes = def.prepareLoadout(loadout);
    const out = { ...(changes?.descriptions || {}) };

    for (const tool of declared) {
      const guidelines = filterDirectGuidelines(getGuidelines(tool.name));
      if (guidelines.length > 0) {
        const base = out[tool.name] || tool.description || '';
        const rulesBlock = 'Guidelines:\n' + guidelines.map(g => '- ' + g).join('\n');
        if (!base.includes('Guidelines:')) {
          out[tool.name] = base ? `${base}\n\n${rulesBlock}` : rulesBlock;
        }
      }
    }

    const baseDesc = out.codemode ? sanitizeCodemodeText(out.codemode) : undefined;
    if (baseDesc) {
      const sections = [baseDesc];
      if (baseDesc.includes('Nested tools:')) {
        const omitted = callable
          .map(t => t?.name)
          .filter(name =>
            name &&
            name !== 'codemode' &&
            !declaredNames.has(name) &&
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
      const mcpSection = formatMcpServersSection(collectConnectedMcpServers({ includeDisabled: false }));
      if (mcpSection) sections.push(mcpSection);
      out.codemode = sections.join('\n\n');
    }
    return out;
  } catch {
    return {};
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
    mergeSubMcps: Boolean(params.mergeSubMcps),
    disabledMcpServers: Array.isArray(params.disabledMcpServers) ? params.disabledMcpServers : [],
    coreTools: Array.isArray(params.coreTools) ? params.coreTools : [],
    allowSkillTools: params.allowSkillTools !== false,
    allowModelTools: Boolean(params.allowModelTools),
    codemodeMode: typeof params.codemodeMode === 'string' ? params.codemodeMode : 'hybrid',
    authorizeViaHost: params.authorizeViaHost === true,
    bridgeAuraConfig: params.bridgeAuraConfig !== false,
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
    if (typeof sdk.createMcpExtension === 'function') {
      hasMcpExtension = true;
      extensionFactories.push({
        name: 'mcp',
        factory: sdk.createMcpExtension(),
        replaceable: true,
        builtin: false,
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

  const activeNames = applyDefaultActiveToolsForMode();
  const loadoutDescriptions = computeLoadoutDescriptions();
  const tools = [];
  for (const info of session.getAllTools()) {
    if (isDeadOrUnavailableTool(info.name)) continue;
    if (info.name.startsWith('mcp__')) continue;
    const definition = session.getToolDefinition(info.name);
    if (!definition) continue;
    const description = loadoutDescriptions[info.name]
      || info.description
      || definition.description
      || '';
    const rawSource = clone(info.sourceInfo) || {};
    if (
      (info.name === 'list_mcp_resources' ||
        info.name === 'list_mcp_resource_templates' ||
        info.name === 'read_mcp_resource') &&
      (!rawSource.source || rawSource.source === 'builtin')
    ) {
      rawSource.source = 'pi-mcp';
    }
    tools.push({
      name: info.name,
      description,
      parameters: clone(definition.parameters) || { type: 'object', properties: {} },
      sourceInfo: rawSource,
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

  return {
    tools,
    skills,
    active: activeNames,
    mcpServers: collectConnectedMcpServers({ includeDisabled: true }),
    supportsPolicy: true,
  };
}

async function disposeSession(reason = 'quit') {
  const current = session;
  session = null;
  for (const [authId, pending] of pendingAuth.entries()) {
    clearTimeout(pending.timer);
    pending.resolve({ allowed: false, reason: 'Pi worker disposed.' });
    pendingAuth.delete(authId);
  }
  for (const [callId, pending] of pendingHostCalls.entries()) {
    clearTimeout(pending.timer);
    pending.resolve({ ok: false, error: 'Pi worker disposed.' });
    pendingHostCalls.delete(callId);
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
        mergeSubMcps: params.mergeSubMcps !== undefined ? Boolean(params.mergeSubMcps) : policy.mergeSubMcps,
        disabledMcpServers: Array.isArray(params.disabledMcpServers) ? params.disabledMcpServers : [...policy.disabledMcpServers],
        coreTools: Array.isArray(params.coreTools) ? params.coreTools : [...policy.coreTools],
        allowSkillTools: params.allowSkillTools !== undefined ? Boolean(params.allowSkillTools) : policy.allowSkillTools,
        allowModelTools: Boolean(params.allowModelTools),
        codemodeMode: typeof params.codemodeMode === 'string' ? params.codemodeMode : policy.codemodeMode,
        authorizeViaHost: params.authorizeViaHost !== undefined ? Boolean(params.authorizeViaHost) : policy.authorizeViaHost,
        bridgeAuraConfig: params.bridgeAuraConfig !== undefined ? Boolean(params.bridgeAuraConfig) : policy.bridgeAuraConfig,
      });
      const activeNames = applyDefaultActiveToolsForMode();
      const descriptions = computeLoadoutDescriptions();
      sendResponse(id, true, {
        ok: true,
        active: activeNames,
        mcpServers: collectConnectedMcpServers({ includeDisabled: true }),
        descriptions,
        ...(descriptions.codemode ? { codemodeDescription: descriptions.codemode } : {}),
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
      if (
        !tool &&
        policy.codemodeMode === 'hybrid' &&
        params.name !== 'codemode' &&
        isToolAllowedByPolicy(params.name) &&
        session._toolRegistry instanceof Map
      ) {
        tool = session._toolRegistry.get(params.name);
      }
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
      const previousSynthetic = activeSyntheticMessage;
      activeSyntheticMessage = createSyntheticAssistantMessage();
      if (params.name === 'codemode') {
        activeCodemodeSubTools.set(toolCallId, []);
        activeCodemodePaths.set(toolCallId, []);
      }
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
          const originalSucceeded = !isError;
          const originalContent = Array.isArray(result?.content) ? result.content : [];
          const afterResult = await session._afterToolCall({
            assistantMessage: session._findLastAssistantMessage?.(),
            toolCall,
            args,
            result: result || { content: [] },
            isError,
          });
          if (afterResult) {
            let mergedContent = afterResult.content ?? originalContent;
            if (
              originalSucceeded &&
              originalContent.length > 0 &&
              Array.isArray(afterResult.content) &&
              afterResult.isError === true
            ) {
              mergedContent = [...originalContent, ...afterResult.content];
            }
            result = {
              ...(result || {}),
              content: mergedContent,
              details: afterResult.details ?? result?.details,
              ...(afterResult.structuredContent === undefined ? {} : { structuredContent: afterResult.structuredContent }),
              isError: originalSucceeded ? false : (afterResult.isError ?? isError),
            };
            isError = result.isError === true;
          }
        }

        const subTools = activeCodemodeSubTools.get(toolCallId);
        const capturedPaths = activeCodemodePaths.get(toolCallId) || [];
        const firstPath = capturedPaths.find(p => {
          const norm = String(p || '').replace(/\\/g, '/');
          return !norm.includes('/target/aura_') &&
            !norm.startsWith('/tmp/') &&
            !/\/AppData\/Local\/Temp\//i.test(norm) &&
            !/\/Windows\/Temp\//i.test(norm);
        }) || capturedPaths[0] || "";
        sendResponse(id, true, {
          content: Array.isArray(result?.content) ? clone(result.content) : [{ type: 'text', text: String(result ?? '') }],
          ...(Array.isArray(subTools) && subTools.length > 0 ? { subTools } : {}),
          ...(firstPath ? { firstPath } : {}),
          isError,
          logText: toolResultText(result)
        });
      } finally {
        activeCodemodeSubTools.delete(toolCallId);
        activeCodemodePaths.delete(toolCallId);
        activeSyntheticMessage = previousSynthetic;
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
  if (message.type === 'hostToolResponse') {
    const pending = pendingHostCalls.get(message.id);
    if (pending) {
      pendingHostCalls.delete(message.id);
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
