import { useMutation, useQuery } from "@tanstack/react-query";
import { Link, useNavigate } from "@tanstack/react-router";
import { useState } from "react";

import { client, type Kind, unwrap } from "~/api/client";
import { systemQuery, versionsQuery } from "~/api/queries";
import { JavaSelect } from "~/components/JavaSelect";
import { fmtBytes } from "~/lib/format";

const kinds: { id: Kind; label: string; desc: string }[] = [
    { id: "paper", label: "Paper", desc: "Fast, plugin support (recommended)" },
    { id: "vanilla", label: "Vanilla", desc: "Official Mojang server" },
    { id: "fabric", label: "Fabric", desc: "Lightweight mod loader" },
    { id: "custom", label: "Custom", desc: "Bring your own jar (Forge, Purpur…)" },
];

export function NewServer() {
    const navigate = useNavigate();
    const system = useQuery(systemQuery()).data;

    const [name, setName] = useState("");
    const [kind, setKind] = useState<Kind>("paper");
    const [chosenVersion, setChosenVersion] = useState("");
    const [memory, setMemory] = useState(2048);
    const [port, setPort] = useState("");
    const [autostart, setAutostart] = useState(true);
    const [startNow, setStartNow] = useState(true);
    const [eula, setEula] = useState(false);
    const [jarSource, setJarSource] = useState("");
    const [javaVersion, setJavaVersion] = useState("");

    const custom = kind === "custom";
    const versionsResult = useQuery({ ...versionsQuery(kind), enabled: !custom });
    const versions = versionsResult.data ?? [];
    // Until the user picks one, the newest version is selected.
    const version = custom ? chosenVersion : chosenVersion || versions[0] || "";

    const nameValid = /^[a-z0-9][a-z0-9_-]{0,31}$/.test(name);
    const maxMem = system ? Math.floor(system.total_memory_bytes / 1024 / 1024 / 512) * 512 : 16384;

    const create = useMutation({
        mutationFn: () =>
            unwrap(
                client.POST("/api/servers", {
                    body: {
                        name,
                        kind,
                        version: custom ? version || "custom" : version,
                        memory_mb: memory,
                        port: Number(port) || undefined,
                        accept_eula: eula,
                        autostart,
                        start: startNow,
                        jar_source: custom && jarSource ? jarSource : undefined,
                        java_override: Number(javaVersion) || undefined,
                    },
                }),
            ),
        onSuccess: (s) => void navigate({ to: "/servers/$name", params: { name: s.name } }),
    });

    const pickKind = (k: Kind) => {
        setKind(k);
        setChosenVersion("");
    };

    const submit = (e: React.SubmitEvent<HTMLFormElement>) => {
        e.preventDefault();
        create.mutate();
    };

    const error = create.isError
        ? create.error.message
        : versionsResult.isError
          ? `Could not load versions: ${versionsResult.error.message}`
          : "";

    return (
        <div className="mx-auto max-w-2xl">
            <Link to="/" className="text-sm text-zinc-400 hover:text-zinc-200">
                ← Servers
            </Link>
            <h1 className="mt-2 mb-6 text-2xl font-semibold tracking-tight">New server</h1>

            <form className="card space-y-6 p-6" onSubmit={submit}>
                <div>
                    <label className="label" htmlFor="name">
                        Name
                    </label>
                    <input
                        id="name"
                        className="input"
                        value={name}
                        onChange={(e) => setName(e.target.value)}
                        placeholder="survival"
                        autoComplete="off"
                    />
                    {name && !nameValid && (
                        <p className="mt-1 text-xs text-red-400">Lowercase letters, digits, - and _ (max 32).</p>
                    )}
                </div>

                <div>
                    <span className="label">Type</span>
                    <div className="grid grid-cols-2 gap-2 sm:grid-cols-4">
                        {kinds.map((k) => (
                            <button
                                key={k.id}
                                type="button"
                                onClick={() => pickKind(k.id)}
                                className={`rounded-lg border p-3 text-left transition-colors ${
                                    kind === k.id
                                        ? "border-emerald-500 bg-emerald-500/10"
                                        : "border-zinc-700 hover:border-zinc-500"
                                }`}
                            >
                                <div className="text-sm font-medium">{k.label}</div>
                                <div className="mt-0.5 text-xs text-zinc-400">{k.desc}</div>
                            </button>
                        ))}
                    </div>
                </div>

                <div className="grid gap-4 sm:grid-cols-2">
                    <div>
                        <label className="label" htmlFor="version">
                            Minecraft version
                        </label>
                        {custom ? (
                            <input
                                id="version"
                                className="input"
                                value={chosenVersion}
                                onChange={(e) => setChosenVersion(e.target.value)}
                                placeholder="e.g. 1.21.1 (used to pick Java)"
                            />
                        ) : (
                            <select
                                id="version"
                                className="input"
                                value={version}
                                onChange={(e) => setChosenVersion(e.target.value)}
                                disabled={versionsResult.isPending}
                            >
                                {versionsResult.isPending && <option>Loading…</option>}
                                {versions.map((v) => (
                                    <option key={v} value={v}>
                                        {v}
                                    </option>
                                ))}
                            </select>
                        )}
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
                            value={port}
                            onChange={(e) => setPort(e.target.value)}
                            placeholder="auto (25565+)"
                        />
                    </div>
                </div>

                <div>
                    <label className="label" htmlFor="memory">
                        Memory: {memory} MB
                    </label>
                    <input
                        id="memory"
                        type="range"
                        className="w-full accent-emerald-500"
                        min="512"
                        max={maxMem}
                        step="256"
                        value={memory}
                        onChange={(e) => setMemory(Number(e.target.value))}
                    />
                    {system && (
                        <p className="mt-1 text-xs text-zinc-500">
                            Host has {fmtBytes(system.total_memory_bytes)} total,{" "}
                            {fmtBytes(system.available_memory_bytes)} available.
                        </p>
                    )}
                </div>

                <div>
                    <label className="label" htmlFor="java">
                        Java version
                    </label>
                    <JavaSelect id="java" value={javaVersion} onChange={setJavaVersion} required={null} />
                    <p className="mt-1 text-xs text-zinc-500">
                        Automatic picks the version this Minecraft version needs, or a newer one you already have.
                    </p>
                </div>

                {custom && (
                    <div>
                        <label className="label" htmlFor="jar">
                            Jar path (on the daemon host)
                        </label>
                        <input
                            id="jar"
                            className="input font-mono"
                            value={jarSource}
                            onChange={(e) => setJarSource(e.target.value)}
                            placeholder="/path/to/server.jar"
                        />
                        <p className="mt-1 text-xs text-zinc-500">
                            Or leave empty and drop <code>server.jar</code> in the server folder.
                        </p>
                    </div>
                )}

                <div className="space-y-2 text-sm">
                    <label className="flex items-center gap-2">
                        <input
                            type="checkbox"
                            className="accent-emerald-500"
                            checked={startNow}
                            onChange={(e) => setStartNow(e.target.checked)}
                        />{" "}
                        Start after install
                    </label>
                    <label className="flex items-center gap-2">
                        <input
                            type="checkbox"
                            className="accent-emerald-500"
                            checked={autostart}
                            onChange={(e) => setAutostart(e.target.checked)}
                        />{" "}
                        Start automatically with the daemon
                    </label>
                    <label className="flex items-start gap-2 rounded-lg border border-zinc-800 bg-zinc-950 p-3">
                        <input
                            type="checkbox"
                            className="mt-0.5 accent-emerald-500"
                            checked={eula}
                            onChange={(e) => setEula(e.target.checked)}
                        />
                        <span>
                            I agree to the{" "}
                            <a
                                className="text-emerald-400 underline"
                                href="https://aka.ms/MinecraftEULA"
                                target="_blank"
                                rel="noreferrer"
                            >
                                Minecraft EULA
                            </a>
                            .
                        </span>
                    </label>
                </div>

                {error && <p className="text-sm text-red-400">{error}</p>}

                <div className="flex justify-end gap-2">
                    <Link to="/" className="btn btn-ghost">
                        Cancel
                    </Link>
                    <button
                        className="btn btn-primary"
                        disabled={create.isPending || !nameValid || !eula || (!custom && !version)}
                    >
                        {create.isPending ? "Creating…" : "Create server"}
                    </button>
                </div>
            </form>
        </div>
    );
}
