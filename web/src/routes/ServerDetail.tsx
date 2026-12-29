import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { Link, useNavigate } from "@tanstack/react-router";
import { useEffect, useRef, useState } from "react";

import { ApiError, client, type ServerInfo, unwrap } from "~/api/client";
import { cacheServer, serverQuery, systemQuery, versionsQuery } from "~/api/queries";
import { Console } from "~/components/Console";
import { JavaSelect } from "~/components/JavaSelect";
import { PropertiesEditor } from "~/components/PropertiesEditor";
import { ServerActions } from "~/components/ServerActions";
import { StatusBadge } from "~/components/StatusBadge";
import { fmtMB, fmtUptime, isActive } from "~/lib/format";

type Tab = "console" | "properties" | "settings";

const tabs: { id: Tab; label: string }[] = [
    { id: "console", label: "Console" },
    { id: "properties", label: "server.properties" },
    { id: "settings", label: "Settings" },
];

interface Form {
    memory_mb: string;
    port: string;
    version: string;
    autostart: boolean;
    auto_restart: boolean;
    stop_timeout_secs: string;
    jvm_args: string;
    java_path: string;
    java_override: string;
    hostnames: string;
    proxy_protocol: boolean;
}

const toForm = (s: ServerInfo): Form => ({
    memory_mb: String(s.memory_mb),
    port: String(s.port),
    version: s.version,
    autostart: s.autostart,
    auto_restart: s.auto_restart,
    stop_timeout_secs: String(s.stop_timeout_secs),
    jvm_args: s.jvm_args.join("\n"),
    java_path: s.java_path ?? "",
    java_override: s.java_override ? String(s.java_override) : "",
    hostnames: s.hostnames.join("\n"),
    proxy_protocol: s.proxy_protocol,
});

/** Keyed by server name, so every server gets fresh state (tab, settings form, console). */
export function ServerDetail({ name }: { name: string }) {
    return <ServerView key={name} name={name} />;
}

function ServerView({ name }: { name: string }) {
    const qc = useQueryClient();
    const navigate = useNavigate();
    const { data: server, error } = useQuery(serverQuery(name));
    const proxy = useQuery(systemQuery()).data?.proxy;

    const [tab, setTab] = useState<Tab>("console");
    const [form, setForm] = useState<Form | null>(null);
    const [saveMsg, setSaveMsg] = useState("");
    const [deleteFiles, setDeleteFiles] = useState(false);
    const [dangerError, setDangerError] = useState("");

    // The settings form is filled once the server first loads; later polls don't overwrite edits.
    const formLoaded = useRef(false);
    useEffect(() => {
        if (server && !formLoaded.current) {
            formLoaded.current = true;
            setForm(toForm(server));
        }
    }, [server]);

    const versions = useQuery({
        ...versionsQuery(server?.kind ?? "paper"),
        enabled: !!server && server.kind !== "custom",
    }).data;

    const openTab = (t: Tab) => {
        // server.properties edits can change the port: refresh the settings form.
        if (t === "settings" && server) setForm(toForm(server));
        setSaveMsg("");
        setTab(t);
    };

    const save = useMutation({
        mutationFn: (f: Form) =>
            unwrap(
                client.PATCH("/api/servers/{name}", {
                    params: { path: { name } },
                    body: {
                        memory_mb: Number(f.memory_mb),
                        port: Number(f.port),
                        version: f.version,
                        autostart: f.autostart,
                        auto_restart: f.auto_restart,
                        stop_timeout_secs: Number(f.stop_timeout_secs),
                        jvm_args: f.jvm_args
                            .split("\n")
                            .map((s) => s.trim())
                            .filter(Boolean),
                        java_path: f.java_path,
                        java_override: Number(f.java_override) || 0,
                        hostnames: f.hostnames
                            .split("\n")
                            .map((s) => s.trim())
                            .filter(Boolean),
                        proxy_protocol: f.proxy_protocol,
                    },
                }),
            ),
        onSuccess: (s) => {
            cacheServer(qc, s);
            setForm(toForm(s));
            setSaveMsg(isActive(s.status) ? "Saved — applies on next restart." : "Saved.");
        },
        onError: (e) => setSaveMsg(`Error: ${e.message}`),
    });

    const reinstall = useMutation({
        mutationFn: () => unwrap(client.POST("/api/servers/{name}/reinstall", { params: { path: { name } } })),
        onSuccess: (s) => cacheServer(qc, s),
        onError: (e) => setDangerError(e.message),
    });

    const remove = useMutation({
        mutationFn: () =>
            unwrap(
                client.DELETE("/api/servers/{name}", {
                    params: { path: { name }, query: { delete_files: deleteFiles } },
                }),
            ),
        onSuccess: async () => {
            qc.removeQueries({ queryKey: ["server", name] });
            await qc.invalidateQueries({ queryKey: ["servers"] });
            void navigate({ to: "/" });
        },
        onError: (e) => setDangerError(e.message),
    });

    if (error instanceof ApiError && error.status === 404) {
        return (
            <>
                <BackLink />
                <p className="mt-6 text-zinc-400">No server named “{name}”.</p>
            </>
        );
    }
    if (!server) {
        return (
            <>
                <BackLink />
                <p className="mt-6 text-zinc-500">Loading…</p>
            </>
        );
    }

    const stopped = !isActive(server.status) && server.status !== "installing";
    const stats = [
        { k: "Players", v: isActive(server.status) ? String(server.players.length) : "–" },
        { k: "CPU", v: isActive(server.status) ? `${server.cpu_percent.toFixed(0)}%` : "–" },
        { k: "Memory", v: `${fmtMB(server.memory_bytes)} / ${server.memory_mb} MB` },
        { k: "Uptime", v: fmtUptime(server.uptime_secs) },
        { k: "Restarts", v: String(server.restarts) },
    ];

    const submit = (e: React.SubmitEvent<HTMLFormElement>) => {
        e.preventDefault();
        if (!form) return;
        setSaveMsg("");
        save.mutate(form);
    };

    const confirmReinstall = () => {
        if (!confirm(`Re-download the server jar for ${name}? World data is kept.`)) return;
        setDangerError("");
        reinstall.mutate();
    };

    const confirmRemove = () => {
        const msg = deleteFiles
            ? `Delete ${name} AND all its files (world included)? This cannot be undone.`
            : `Remove ${name} from mcsd? Files are kept on disk.`;
        if (!confirm(msg)) return;
        setDangerError("");
        remove.mutate();
    };

    const field = <K extends keyof Form>(key: K, value: Form[K]) => setForm((f) => (f ? { ...f, [key]: value } : f));

    return (
        <>
            <BackLink />

            <div className="mt-2 mb-6 flex flex-wrap items-start justify-between gap-4">
                <div>
                    <div className="flex items-center gap-3">
                        <h1 className="text-2xl font-semibold tracking-tight">{server.name}</h1>
                        <StatusBadge status={server.status} />
                    </div>
                    <p className="mt-1 text-sm text-zinc-400 capitalize">
                        {server.kind} {server.version} · port {server.port} · Java {server.java_major ?? "?"}
                    </p>
                    {server.addresses.length > 0 && (
                        <p className="mt-1 text-sm text-zinc-400">
                            Join at{" "}
                            {server.addresses.map((a, i) => (
                                <span key={a}>
                                    {i > 0 && ", "}
                                    <code className="text-zinc-200">{a}</code>
                                </span>
                            ))}
                        </p>
                    )}
                </div>
                <ServerActions server={server} />
            </div>

            {server.status === "installing" && (
                <div className="card mb-4 border-violet-900 p-4 text-sm text-violet-200">
                    Installing… {server.progress ?? ""}
                </div>
            )}
            {server.last_error && (server.status === "error" || server.status === "crashed") && (
                <div className="card mb-4 border-red-900 p-4 text-sm text-red-300">{server.last_error}</div>
            )}

            <div className="mb-6 grid grid-cols-2 gap-3 sm:grid-cols-5">
                {stats.map((stat) => (
                    <div key={stat.k} className="card px-4 py-3">
                        <div className="text-xs text-zinc-500">{stat.k}</div>
                        <div className="mt-0.5 font-medium">{stat.v}</div>
                    </div>
                ))}
            </div>

            {server.players.length > 0 && (
                <div className="mb-6 flex flex-wrap gap-2">
                    {server.players.map((p) => (
                        <span
                            key={p}
                            className="flex items-center gap-2 rounded-full border border-zinc-800 bg-zinc-900 py-1 pr-3 pl-1 text-sm"
                        >
                            <img
                                src={`https://mc-heads.net/avatar/${encodeURIComponent(p)}/20`}
                                alt=""
                                className="h-5 w-5 rounded-full"
                            />
                            {p}
                        </span>
                    ))}
                </div>
            )}

            <div className="mb-4 flex gap-1 border-b border-zinc-800">
                {tabs.map((t) => (
                    <button
                        key={t.id}
                        className={`-mb-px border-b-2 px-4 py-2 text-sm font-medium transition-colors ${
                            tab === t.id
                                ? "border-emerald-500 text-white"
                                : "border-transparent text-zinc-400 hover:text-zinc-200"
                        }`}
                        onClick={() => openTab(t.id)}
                    >
                        {t.label}
                    </button>
                ))}
            </div>

            {/* Kept mounted while hidden so the console websocket survives tab switches. */}
            <div className={tab === "console" ? "" : "hidden"}>
                <Console name={name} active={isActive(server.status)} />
            </div>

            {tab === "properties" && <PropertiesEditor name={name} running={isActive(server.status)} />}

            {tab === "settings" && form && (
                <div className="grid gap-6 lg:grid-cols-3">
                    <form className="card space-y-4 p-6 lg:col-span-2" onSubmit={submit}>
                        <h2 className="font-semibold">Settings</h2>
                        <div className="grid gap-4 sm:grid-cols-3">
                            <div>
                                <label className="label" htmlFor="mem">
                                    Memory (MB)
                                </label>
                                <input
                                    id="mem"
                                    className="input"
                                    type="number"
                                    min="512"
                                    step="256"
                                    value={form.memory_mb}
                                    onChange={(e) => field("memory_mb", e.target.value)}
                                />
                            </div>
                            <div>
                                <label className="label" htmlFor="port">
                                    Port
                                </label>
                                <input
                                    id="port"
                                    className="input"
                                    type="number"
                                    min="1024"
                                    max="65535"
                                    value={form.port}
                                    onChange={(e) => field("port", e.target.value)}
                                />
                            </div>
                            <div>
                                <label className="label" htmlFor="ver">
                                    Version
                                </label>
                                {server.kind === "custom" || !versions?.length ? (
                                    <input
                                        id="ver"
                                        className="input"
                                        value={form.version}
                                        onChange={(e) => field("version", e.target.value)}
                                        disabled={!stopped}
                                    />
                                ) : (
                                    <select
                                        id="ver"
                                        className="input"
                                        value={form.version}
                                        onChange={(e) => field("version", e.target.value)}
                                        disabled={!stopped}
                                        title={stopped ? "" : "Stop the server to change version"}
                                    >
                                        {versions.map((v) => (
                                            <option key={v} value={v}>
                                                {v}
                                            </option>
                                        ))}
                                    </select>
                                )}
                            </div>
                        </div>
                        <div>
                            <label className="label" htmlFor="jv">
                                Java version
                            </label>
                            <JavaSelect
                                id="jv"
                                value={form.java_override}
                                onChange={(v) => field("java_override", v)}
                                required={server.kind === "custom" ? null : server.java_major}
                            />
                            <p className="mt-1 text-xs text-zinc-500">
                                Automatic picks the version Minecraft needs, or a newer one you already have. The Java
                                binary below takes priority over this.
                            </p>
                        </div>
                        <div className="grid gap-4 sm:grid-cols-2">
                            <div>
                                <label className="label" htmlFor="jp">
                                    Java binary (empty = automatic)
                                </label>
                                <input
                                    id="jp"
                                    className="input font-mono"
                                    value={form.java_path}
                                    onChange={(e) => field("java_path", e.target.value)}
                                    placeholder="auto"
                                />
                            </div>
                            <div>
                                <label className="label" htmlFor="st">
                                    Stop timeout (seconds)
                                </label>
                                <input
                                    id="st"
                                    className="input"
                                    type="number"
                                    min="5"
                                    value={form.stop_timeout_secs}
                                    onChange={(e) => field("stop_timeout_secs", e.target.value)}
                                />
                            </div>
                        </div>
                        <div>
                            <label className="label" htmlFor="jvm">
                                Extra JVM arguments (one per line)
                            </label>
                            <textarea
                                id="jvm"
                                className="input h-24 font-mono"
                                value={form.jvm_args}
                                onChange={(e) => field("jvm_args", e.target.value)}
                                placeholder="-XX:+UseG1GC"
                            />
                        </div>
                        <div>
                            <label className="label" htmlFor="hosts">
                                Extra hostnames (one per line)
                            </label>
                            <textarea
                                id="hosts"
                                className="input h-20 font-mono"
                                value={form.hostnames}
                                onChange={(e) => field("hostnames", e.target.value)}
                                placeholder="play.example.com"
                            />
                            <p className="mt-1 text-xs text-zinc-500">
                                {proxy?.enabled
                                    ? `Players joining on port ${proxy.bind.split(":").pop() ?? ""} with one of these names reach this server, as do those using ${
                                          proxy.domain
                                              ? `${server.name}.${proxy.domain}`
                                              : `${server.name}.<any domain>`
                                      }.`
                                    : "The Minecraft proxy is off: enable [proxy] in config.toml to route players by hostname."}
                            </p>
                        </div>
                        <label className="flex items-start gap-2 text-sm">
                            <input
                                type="checkbox"
                                className="mt-0.5 accent-emerald-500"
                                checked={form.proxy_protocol}
                                onChange={(e) => field("proxy_protocol", e.target.checked)}
                                disabled={server.kind === "vanilla"}
                            />
                            <span>
                                Pass real player IPs (PROXY protocol)
                                <span className="block text-xs text-zinc-500">
                                    {server.kind === "paper"
                                        ? "mcsd sets it up in Paper's config on the next start."
                                        : server.kind === "vanilla"
                                          ? "Vanilla servers don't support it."
                                          : "The server must support it (Fabric: a mod), or players can't join."}
                                </span>
                            </span>
                        </label>
                        <div className="flex flex-wrap gap-6 text-sm">
                            <label className="flex items-center gap-2">
                                <input
                                    type="checkbox"
                                    className="accent-emerald-500"
                                    checked={form.autostart}
                                    onChange={(e) => field("autostart", e.target.checked)}
                                />{" "}
                                Start with daemon
                            </label>
                            <label className="flex items-center gap-2">
                                <input
                                    type="checkbox"
                                    className="accent-emerald-500"
                                    checked={form.auto_restart}
                                    onChange={(e) => field("auto_restart", e.target.checked)}
                                />{" "}
                                Restart on crash
                            </label>
                        </div>
                        <div className="flex items-center justify-end gap-3">
                            {saveMsg && (
                                <span
                                    className={`text-sm ${saveMsg.startsWith("Error") ? "text-red-400" : "text-zinc-400"}`}
                                >
                                    {saveMsg}
                                </span>
                            )}
                            <button className="btn btn-primary" disabled={save.isPending}>
                                {save.isPending ? "Saving…" : "Save settings"}
                            </button>
                        </div>
                    </form>

                    <div className="space-y-6">
                        <div className="card space-y-2 p-6 text-sm">
                            <h2 className="mb-2 font-semibold">Details</h2>
                            <p className="text-zinc-400">Directory</p>
                            <p className="font-mono text-xs break-all">{server.dir}</p>
                            {server.pid && (
                                <p className="text-zinc-400">
                                    PID <span className="font-mono text-zinc-200">{server.pid}</span>
                                </p>
                            )}
                            {server.last_exit && (
                                <p className="text-zinc-400">
                                    Last exit: <span className="text-zinc-200">{server.last_exit}</span>
                                </p>
                            )}
                        </div>
                        <div className="card space-y-4 border-red-950 p-6">
                            <h2 className="font-semibold text-red-300">Danger zone</h2>
                            <button
                                className="btn btn-ghost w-full"
                                disabled={!stopped || server.kind === "custom"}
                                onClick={confirmReinstall}
                            >
                                Re-download server jar
                            </button>
                            <label className="flex items-center gap-2 text-sm">
                                <input
                                    type="checkbox"
                                    className="accent-red-500"
                                    checked={deleteFiles}
                                    onChange={(e) => setDeleteFiles(e.target.checked)}
                                />{" "}
                                Also delete world &amp; files
                            </label>
                            <button className="btn btn-danger w-full" disabled={!stopped} onClick={confirmRemove}>
                                Delete server
                            </button>
                            {!stopped && <p className="text-xs text-zinc-500">Stop the server first.</p>}
                            {dangerError && <p className="text-xs text-red-400">{dangerError}</p>}
                        </div>
                    </div>
                </div>
            )}
        </>
    );
}

function BackLink() {
    return (
        <Link to="/" className="text-sm text-zinc-400 hover:text-zinc-200">
            ← Servers
        </Link>
    );
}
