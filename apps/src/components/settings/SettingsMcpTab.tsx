import { useEffect, useMemo, useState } from "react";
import { Check, Copy, Server } from "lucide-react";
import { API_BASE, apiFetch } from "../../lib/api";

const scopes = [
  { id: "readonly", label: "Read only" },
  { id: "studio", label: "Studio author" },
  { id: "render", label: "Studio render" },
] as const;
type Scope = (typeof scopes)[number]["id"];
type EngineInfo = { hostname?: string; host?: string; port?: number; url?: string };

export function SettingsMcpTab() {
  const [scope, setScope] = useState<Scope>(() => (localStorage.getItem("aetheria_mcp_scope") as Scope) || "studio");
  const [endpoint, setEndpoint] = useState("");
  const [available, setAvailable] = useState(false);
  const [copied, setCopied] = useState("");

  useEffect(() => {
    let current = true;
    apiFetch(`${API_BASE}/desktop/engine-info`)
      .then(async (response) => {
        if (!response.ok) throw new Error("Engine unavailable");
        return (await response.json()) as EngineInfo;
      })
      .then((info) => {
        if (!current) return;
        const base = info.url || `http://${info.hostname || info.host || "127.0.0.1"}:${info.port || 4196}`;
        setEndpoint(`${base.replace(/\/$/, "")}/mcp`);
        setAvailable(true);
      })
      .catch(() => {
        if (current) setAvailable(false);
      });
    return () => { current = false; };
  }, []);

  const config = useMemo(() => JSON.stringify({
    mcpServers: {
      aetheria: {
        command: "aetheria-engine",
        args: ["--mcp", "--scope", scope],
      },
    },
  }, null, 2), [scope]);
  const codexConfig = `[mcp_servers.aetheria]\ncommand = "aetheria-engine"\nargs = ["--mcp", "--scope", "${scope}"]`;

  async function copy(target: string, text: string) {
    try {
      await navigator.clipboard.writeText(text);
      setCopied(target);
      window.setTimeout(() => setCopied(""), 1600);
    } catch {
      setCopied("");
    }
  }

  function chooseScope(value: Scope) {
    setScope(value);
    localStorage.setItem("aetheria_mcp_scope", value);
  }

  return (
    <section aria-labelledby="mcp-heading" className="space-y-4 max-w-2xl">
      <div>
        <h2 id="mcp-heading" className="flex items-center gap-2 text-base font-bold text-[var(--text-primary)]">
          <Server aria-hidden="true" className="h-4 w-4" /> MCP connections
        </h2>
        <p className="mt-1 text-xs text-[var(--text-secondary)]">Connect Claude Code, Codex, or Cursor to Aetheria tools.</p>
      </div>

      <div className="flex flex-wrap items-center justify-between gap-3 rounded-xl border border-[var(--border-color)] bg-[var(--bg-app)] p-3">
        <div>
          <p className="text-sm font-semibold text-[var(--text-primary)]">Engine status</p>
          <p role="status" className="text-xs text-[var(--text-secondary)]">
            <span className={`mr-1.5 inline-block h-2 w-2 rounded-full ${available ? "bg-[var(--btn-primary-bg)]" : "bg-[var(--text-muted)]"}`} />
            {available ? "Engine info available (MCP not probed)" : "Engine info unavailable (MCP not probed)"}
          </p>
        </div>
        <code className="break-all text-xs text-[var(--text-secondary)]">{endpoint || "http://127.0.0.1:4196/mcp"}</code>
      </div>

      <div className="space-y-2">
        <label htmlFor="mcp-scope" className="block text-sm font-semibold text-[var(--text-primary)]">Tool access scope</label>
        <select
          id="mcp-scope"
          value={scope}
          onChange={(event) => chooseScope(event.target.value as Scope)}
          className="h-9 w-full rounded-lg border border-[var(--border-color)] bg-[var(--bg-app)] px-3 text-sm text-[var(--text-primary)] focus-visible:outline focus-visible:outline-2 focus-visible:outline-[var(--accent-color)]"
        >
          {scopes.map((item) => <option key={item.id} value={item.id}>{item.label}</option>)}
        </select>
        <p className="text-xs text-[var(--text-secondary)]">Read only blocks changes and rendering. Studio render allows authoring and rendering tools.</p>
      </div>

      <div className="space-y-2">
        <h3 className="text-sm font-semibold text-[var(--text-primary)]">Client configuration</h3>
        <pre className="overflow-x-auto rounded-lg border border-[var(--border-color)] bg-[var(--bg-app)] p-3 text-xs text-[var(--text-secondary)]"><code>{config}</code></pre>
        <div className="flex flex-wrap items-center gap-2">
          {(["Claude Code", "Codex", "Cursor"] as const).map((client) => (
            <button
              key={client}
              type="button"
              onClick={() => void copy(client, client === "Codex" ? codexConfig : config)}
              className="inline-flex h-8 items-center gap-1.5 rounded-lg border border-[var(--border-color)] px-3 text-xs font-semibold text-[var(--text-primary)] hover:bg-[var(--bg-hover)] focus-visible:outline focus-visible:outline-2 focus-visible:outline-[var(--accent-color)]"
            >
              {copied === client ? <Check aria-hidden="true" className="h-3.5 w-3.5" /> : <Copy aria-hidden="true" className="h-3.5 w-3.5" />}
              {copied === client ? `Copied ${client}` : `Copy ${client} config`}
            </button>
          ))}
        </div>
        <p className="text-xs text-[var(--text-secondary)]">Stdio uses <code>aetheria-engine --mcp --scope {scope}</code>. HTTP endpoint: <code>{endpoint || "http://127.0.0.1:4196/mcp"}</code>.</p>
      </div>
    </section>
  );
}
