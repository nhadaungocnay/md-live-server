/**
 * agent-providers.mjs - Hybrid Multi-Agent & Multi-Provider Engine
 * Supports local CLI Agents (agy, claude, codex, gemini, custom)
 * and OpenAI-compatible HTTP / Local LLM APIs (Gemini, OpenAI, OpenRouter, Ollama, Custom).
 */

import { spawn, execFileSync } from 'child_process';

export const DEFAULT_PROVIDERS = [
  // Group: CLI Agents (Local)
  {
    id: 'agy',
    name: 'Antigravity (agy)',
    group: 'agent',
    type: 'cli',
    command: 'agy --continue --print',
    model: '',
    modelFlag: '--model',
    enabled: true,
  },
  {
    id: 'claude',
    name: 'Claude Code',
    group: 'agent',
    type: 'cli',
    command: 'claude -p',
    model: '',
    modelFlag: '--model',
    enabled: true,
  },
  {
    id: 'codex',
    name: 'Codex CLI',
    group: 'agent',
    type: 'cli',
    command: 'codex exec',
    model: '',
    modelFlag: '-m',
    enabled: true,
  },
  {
    id: 'gemini-cli',
    name: 'Gemini CLI',
    group: 'agent',
    type: 'cli',
    command: 'gemini -p',
    model: '',
    modelFlag: '-m',
    enabled: true,
  },
  {
    id: 'opencode',
    name: 'OpenCode CLI',
    group: 'agent',
    type: 'cli',
    command: 'opencode run',
    model: '',
    modelFlag: '-m',
    enabled: true,
  },

  // Group: HTTP API & Local LLM Providers (OpenAI-compatible)
  {
    id: 'gemini-api',
    name: 'Google Gemini API',
    group: 'provider',
    type: 'openai',
    baseUrl: 'https://generativelanguage.googleapis.com/v1beta/openai',
    model: 'gemini-2.5-flash',
    apiKey: '',
    requiresKey: true,
    enabled: true,
  },
  {
    id: 'openai',
    name: 'OpenAI (ChatGPT)',
    group: 'provider',
    type: 'openai',
    baseUrl: 'https://api.openai.com/v1',
    model: 'gpt-4o-mini',
    apiKey: '',
    requiresKey: true,
    enabled: true,
  },
  {
    id: 'openrouter',
    name: 'OpenRouter',
    group: 'provider',
    type: 'openai',
    baseUrl: 'https://openrouter.ai/api/v1',
    model: 'anthropic/claude-sonnet-4',
    apiKey: '',
    requiresKey: true,
    enabled: true,
  },
  {
    id: 'ollama',
    name: 'Ollama (Local)',
    group: 'provider',
    type: 'openai',
    baseUrl: 'http://localhost:11434/v1',
    model: 'llama3.2',
    apiKey: '',
    requiresKey: false,
    enabled: true,
  },
];

const commandAvailabilityCache = new Map();

export function splitCommandArgs(commandStr) {
  const tokens = [];
  const regex = /"([^"]*)"|'([^']*)'|(\S+)/g;
  let match;
  while ((match = regex.exec((commandStr || '').trim())) !== null) {
    tokens.push(match[1] ?? match[2] ?? match[3]);
  }
  return tokens;
}

export function detectCommandAvailable(commandStr) {
  const [cmd] = splitCommandArgs(commandStr);
  if (!cmd) return false;
  if (commandAvailabilityCache.has(cmd)) {
    return commandAvailabilityCache.get(cmd);
  }
  let ok = false;
  try {
    const checker = process.platform === 'win32' ? 'where' : 'which';
    execFileSync(checker, [cmd], { stdio: 'ignore', timeout: 1500 });
    ok = true;
  } catch {
    ok = false;
  }
  commandAvailabilityCache.set(cmd, ok);
  return ok;
}

export function mergeAgentConfig(saved, defaultAgyCmd = 'agy --continue --print') {
  const savedProviders = Array.isArray(saved?.providers) ? saved.providers : [];
  const byId = new Map(savedProviders.map(p => [p.id, p]));

  const providers = DEFAULT_PROVIDERS.map(def => {
    const base = { ...def };
    if (def.id === 'agy' && defaultAgyCmd) {
      base.command = defaultAgyCmd;
    }
    const existing = byId.get(def.id);
    if (!existing) return base;
    return {
      ...base,
      ...(typeof existing.name === 'string' && existing.name.trim() ? { name: existing.name.trim() } : {}),
      ...(typeof existing.enabled === 'boolean' ? { enabled: existing.enabled } : {}),
      ...(base.type === 'cli' && typeof existing.command === 'string' ? { command: existing.command } : {}),
      ...(base.type === 'cli' && typeof existing.model === 'string' ? { model: existing.model } : {}),
      ...(base.type === 'cli' && typeof existing.modelFlag === 'string' ? { modelFlag: existing.modelFlag } : {}),
      ...(base.type === 'openai' && typeof existing.baseUrl === 'string' ? { baseUrl: existing.baseUrl } : {}),
      ...(base.type === 'openai' && typeof existing.model === 'string' ? { model: existing.model } : {}),
      ...(base.type === 'openai' && typeof existing.apiKey === 'string' ? { apiKey: existing.apiKey } : {}),
    };
  });

  const defaultIds = new Set(DEFAULT_PROVIDERS.map(d => d.id));
  const customProviders = savedProviders
    .filter(p => p && typeof p.id === 'string' && !defaultIds.has(p.id))
    .map(p => ({
      id: p.id,
      name: typeof p.name === 'string' && p.name.trim() ? p.name.trim() : p.id,
      group: p.group === 'provider' ? 'provider' : 'agent',
      type: p.type === 'openai' ? 'openai' : 'cli',
      enabled: typeof p.enabled === 'boolean' ? p.enabled : true,
      custom: true,
      ...(p.type === 'openai'
        ? {
            baseUrl: typeof p.baseUrl === 'string' ? p.baseUrl : '',
            model: typeof p.model === 'string' ? p.model : '',
            apiKey: typeof p.apiKey === 'string' ? p.apiKey : '',
            requiresKey: false,
          }
        : {
            command: typeof p.command === 'string' ? p.command : '',
            model: typeof p.model === 'string' ? p.model : '',
            modelFlag: typeof p.modelFlag === 'string' ? p.modelFlag : '-m',
          }),
    }));

  const allProviders = [...providers, ...customProviders];

  const activeProviderId =
    typeof saved?.activeProviderId === 'string' && allProviders.some(p => p.id === saved.activeProviderId)
      ? saved.activeProviderId
      : 'agy';

  return { activeProviderId, providers: allProviders };
}

export function sanitizeAgentsForClient(agentsCfg) {
  const providers = (agentsCfg?.providers || []).map(p => {
    const base = {
      id: p.id,
      name: p.name,
      group: p.group,
      type: p.type,
      enabled: Boolean(p.enabled),
      custom: Boolean(p.custom),
    };
    if (p.type === 'cli') {
      return {
        ...base,
        command: p.command || '',
        model: p.model || '',
        modelFlag: p.modelFlag || '--model',
        available: detectCommandAvailable(p.command),
      };
    }
    return {
      ...base,
      baseUrl: p.baseUrl || '',
      model: p.model || '',
      requiresKey: Boolean(p.requiresKey),
      hasApiKey: Boolean(p.apiKey && p.apiKey.trim()),
    };
  });

  return {
    activeProviderId: agentsCfg?.activeProviderId || 'agy',
    providers,
  };
}

export async function streamAgentResponse({ provider, prompt, systemPrompt, cwd, signal, onChunk, onDone, onError }) {
  if (!provider) {
    onError(new Error('Provider không tồn tại.'));
    return;
  }

  if (provider.type === 'cli') {
    const tokens = splitCommandArgs(provider.command);
    if (tokens.length === 0) {
      onError(new Error(`Chưa cấu hình lệnh CLI cho ${provider.name}.`));
      return;
    }
    const [cmd, ...cmdArgs] = tokens;
    const modelArgs = provider.model && provider.model.trim()
      ? [provider.modelFlag || '--model', provider.model.trim()]
      : [];
    const finalArgs = [...cmdArgs, ...modelArgs, prompt];

    const child = spawn(cmd, finalArgs, {
      cwd,
      env: process.env,
      shell: false,
    });

    const onAbort = () => {
      try {
        child.kill('SIGTERM');
      } catch {}
    };
    if (signal) {
      if (signal.aborted) {
        onAbort();
        onDone(0);
        return;
      }
      signal.addEventListener('abort', onAbort, { once: true });
    }

    child.stdout.on('data', d => onChunk(d.toString(), false));
    child.stderr.on('data', d => onChunk(d.toString(), true));

    child.on('close', code => {
      if (signal) signal.removeEventListener('abort', onAbort);
      onDone(code ?? 0);
    });

    child.on('error', err => {
      if (signal) signal.removeEventListener('abort', onAbort);
      onError(err);
    });
    return;
  }

  if (provider.type === 'openai') {
    const baseUrl = (provider.baseUrl || '').replace(/\/+$/, '');
    if (!baseUrl) {
      onError(new Error(`Chưa cấu hình Base URL cho ${provider.name}.`));
      return;
    }
    if (!provider.model) {
      onError(new Error(`Chưa cấu hình Model cho ${provider.name}.`));
      return;
    }
    if (provider.requiresKey && !provider.apiKey?.trim()) {
      onError(new Error(`Chưa nhập API Key cho ${provider.name}. Bấm ⚙️ để cấu hình.`));
      return;
    }

    const headers = { 'Content-Type': 'application/json' };
    if (provider.apiKey && provider.apiKey.trim()) {
      headers['Authorization'] = `Bearer ${provider.apiKey.trim()}`;
    }

    const messages = [];
    if (systemPrompt) {
      messages.push({ role: 'system', content: systemPrompt });
    }
    messages.push({ role: 'user', content: prompt });

    try {
      const res = await fetch(`${baseUrl}/chat/completions`, {
        method: 'POST',
        headers,
        body: JSON.stringify({
          model: provider.model,
          messages,
          stream: true,
        }),
        signal,
      });

      if (!res.ok) {
        const errText = await res.text().catch(() => '');
        let detail = errText;
        try {
          const parsed = JSON.parse(errText);
          detail = parsed?.error?.message || parsed?.message || errText;
        } catch {}
        onError(new Error(`HTTP ${res.status}: ${detail || res.statusText}`));
        return;
      }

      if (!res.body) {
        onError(new Error('Provider không trả về stream.'));
        return;
      }

      const reader = res.body.getReader();
      const decoder = new TextDecoder();
      let buf = '';

      while (true) {
        const { done, value } = await reader.read();
        if (done) break;
        buf += decoder.decode(value, { stream: true });

        let nlIdx;
        while ((nlIdx = buf.indexOf('\n')) !== -1) {
          const line = buf.slice(0, nlIdx).trim();
          buf = buf.slice(nlIdx + 1);
          if (!line || !line.startsWith('data:')) continue;
          const dataStr = line.slice(5).trim();
          if (dataStr === '[DONE]') {
            onDone(0);
            return;
          }
          try {
            const parsed = JSON.parse(dataStr);
            const delta = parsed?.choices?.[0]?.delta?.content;
            if (typeof delta === 'string' && delta.length > 0) {
              onChunk(delta, false);
            }
          } catch {}
        }
      }

      onDone(0);
    } catch (err) {
      if (err?.name === 'AbortError') {
        onDone(0);
        return;
      }
      onError(err);
    }
    return;
  }

  onError(new Error(`Loại provider không được hỗ trợ: ${provider.type}`));
}
