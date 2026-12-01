const fs = require('fs');
const os = require('os');
const path = require('path');
const { pathToFileURL } = require('url');
const { randomUUID } = require('crypto');
const readline = require('readline');

let session = null;
let sdkModule = null;
const inFlight = new Map();
const pendingAuth = new Map();
const policy = {
  enforced: false,
  authorizeViaHost: false,
  allowedTools: new Set(),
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

function isToolAllowedByPolicy(name) {
  if (!name || name === 'codemode') return false;
  if (!policy.allowModelTools && name === 'subagent') return false;
  if (policy.enforced) return policy.allowedTools.has(name);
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

function createAuraPolicyExtension() {
  return (pi) => {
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

      if (policy.enforced) {
        if (!policy.allowModelTools && name === 'subagent') {
          return {
            block: true,
            reason: `Capability '${name}' requires piAllowModelTools in Aura Settings.`,
          };
        }
        if (!policy.allowedTools.has(name)) {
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

async function waitForFastLocalMcpServers(targetSession, cwd, agentDir, timeoutMs = 1500) {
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
    return changes?.descriptions?.codemode;
  } catch {
    return undefined;
  }
}

async function initialize(params) {
  if (session) return { tools: [], skills: [], supportsPolicy: true };
  const sdk = await import(pathToFileURL(params.packageEntry).href);
  sdkModule = sdk;
  const sessionManager = sdk.SessionManager?.inMemory
    ? sdk.SessionManager.inMemory(params.cwd)
    : undefined;

  applyPolicy({
    allowedTools: Array.isArray(params.allowedTools) ? params.allowedTools : undefined,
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
    if (typeof sdk.createToolSearchExtension === 'function') {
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
    await waitForFastLocalMcpServers(session, params.cwd, agentDir, 1500);
  }

  session.setActiveToolsByName([]);

  const dynamicCodemodeDescription = computeCodemodeDescription();
  const tools = [];
  for (const info of session.getAllTools()) {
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

  return { tools, skills, supportsPolicy: true };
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
        allowModelTools: Boolean(params.allowModelTools),
        codemodeMode: typeof params.codemodeMode === 'string' ? params.codemodeMode : policy.codemodeMode,
        authorizeViaHost: params.authorizeViaHost !== undefined ? Boolean(params.authorizeViaHost) : policy.authorizeViaHost,
      });
      const codemodeDescription = computeCodemodeDescription();
      sendResponse(id, true, {
        ok: true,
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

if (process.send) {
  process.on('message', receiveMessage);
  process.on('disconnect', () => {
    void disposeSession('quit').finally(() => process.exit(0));
  });
} else {
  const input = readline.createInterface({ input: process.stdin, crlfDelay: Infinity });
  input.on('line', line => {
    try { receiveMessage(JSON.parse(line)); } catch {}
  });
  input.on('close', () => {
    void disposeSession('quit').finally(() => process.exit(0));
  });
}
