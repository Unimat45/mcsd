import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { useEffect, useRef, useState } from "react";

import { client, unwrap } from "~/api/client";
import { proxySettingsQuery, serversQuery, systemQuery } from "~/api/queries";

interface ProxyForm {
    enabled: boolean;
    bind: string;
    domain: string;
    default_server: string;
}

export function Settings() {
    const qc = useQueryClient();
    const status = useQuery(proxySettingsQuery());
    const servers = useQuery(serversQuery()).data ?? [];
    const system = useQuery(systemQuery()).data;

    const [form, setForm] = useState<ProxyForm | null>(null);
    // Filled once; later refetches don't overwrite edits.
    const loaded = useRef(false);
    useEffect(() => {
        if (status.data && !loaded.current) {
            loaded.current = true;
            setForm({ ...status.data.config });
        }
    }, [status.data]);

    const save = useMutation({
        mutationFn: (f: ProxyForm) => unwrap(client.PUT("/api/settings/proxy", { body: f })),
        onSuccess: async (s) => {
            qc.setQueryData(proxySettingsQuery().queryKey, s);
            setForm({ ...s.config });
            // Join addresses and the hints on server pages depend on these settings.
            await qc.invalidateQueries({ queryKey: ["system"] });
            await qc.invalidateQueries({ queryKey: ["servers"] });
            await qc.invalidateQueries({ queryKey: ["server"] });
        },
    });

    const field = <K extends keyof ProxyForm>(key: K, value: ProxyForm[K]) => {
        save.reset();
        setForm((f) => (f ? { ...f, [key]: value } : f));
    };

    const submit = (e: React.SubmitEvent<HTMLFormElement>) => {
        e.preventDefault();
        if (form) save.mutate(form);
    };

    const current = status.data;
    const port = form?.bind.split(":").pop() ?? "";
    const sample = servers[0]?.name ?? "survival";
    const domain = form?.domain.trim().replace(/^\.+|\.+$/g, "");
    const example = `${sample}.${domain || "10.0.0.5.nip.io"}${port && port !== "25565" ? `:${port}` : ""}`;

    return (
        <div className="mx-auto max-w-3xl">
            <h1 className="mb-6 text-2xl font-semibold tracking-tight">Settings</h1>

            {status.isError && (
                <div className="card mb-6 border-red-900 p-4 text-sm text-red-300">{status.error.message}</div>
            )}

            {form && current && (
                <form className="card space-y-5 p-6" onSubmit={submit}>
                    <div className="flex items-start justify-between gap-4">
                        <div>
                            <h2 className="font-semibold">Minecraft proxy</h2>
                            <p className="mt-1 text-sm text-zinc-400">
                                Players join every server through one port. Each one is sent to the right server by the
                                address they type.
                            </p>
                        </div>
                        <span
                            className={`shrink-0 rounded-full px-2.5 py-0.5 text-xs font-medium ${
                                current.listening ? "bg-emerald-500/15 text-emerald-300" : "bg-zinc-800 text-zinc-400"
                            }`}
                        >
                            {current.listening ? `Listening on ${current.listening}` : "Off"}
                        </span>
                    </div>

                    <label className="flex items-center gap-2 text-sm">
                        <input
                            type="checkbox"
                            className="accent-emerald-500"
                            checked={form.enabled}
                            onChange={(e) => field("enabled", e.target.checked)}
                        />
                        Enable the proxy
                    </label>

                    <div className="grid gap-4 sm:grid-cols-2">
                        <div>
                            <label className="label" htmlFor="bind">
                                Listen address
                            </label>
                            <input
                                id="bind"
                                className="input font-mono"
                                value={form.bind}
                                onChange={(e) => field("bind", e.target.value)}
                                placeholder="0.0.0.0:25565"
                            />
                            <p className="mt-1 text-xs text-zinc-500">
                                0.0.0.0 accepts players from the network, 127.0.0.1 only from this machine.
                            </p>
                        </div>
                        <div>
                            <label className="label" htmlFor="domain">
                                Domain
                            </label>
                            <input
                                id="domain"
                                className="input font-mono"
                                value={form.domain}
                                onChange={(e) => field("domain", e.target.value)}
                                placeholder="none"
                            />
                            <p className="mt-1 text-xs text-zinc-500">
                                With mc.example.com, survival.mc.example.com joins the server “survival”. Empty: the
                                first part of any address is used.
                            </p>
                        </div>
                    </div>

                    <div>
                        <label className="label" htmlFor="default">
                            Default server
                        </label>
                        <select
                            id="default"
                            className="input"
                            value={form.default_server}
                            onChange={(e) => field("default_server", e.target.value)}
                        >
                            <option value="">Automatic (the only server, if there is just one)</option>
                            {servers.map((s) => (
                                <option key={s.name} value={s.name}>
                                    {s.name}
                                </option>
                            ))}
                        </select>
                        <p className="mt-1 text-xs text-zinc-500">
                            For players who type an IP address or a name that matches no server.
                        </p>
                    </div>

                    <p className="rounded-lg border border-zinc-800 bg-zinc-950 px-3 py-2 text-sm text-zinc-400">
                        Example: players join <span className="text-zinc-200">{sample}</span> at{" "}
                        <code className="text-emerald-300">{example}</code>
                        {!domain && " (nip.io turns any IP into a name, no DNS setup needed)"}
                    </p>

                    {current.restart_needed.length > 0 && (
                        <div className="rounded-lg border border-amber-900 bg-amber-950/40 p-3 text-sm text-amber-200">
                            Restart {current.restart_needed.join(", ")} to apply the “real player IPs” setting. Until
                            then, players may not be able to join {current.restart_needed.length > 1 ? "them" : "it"}.
                        </div>
                    )}

                    <div className="flex items-center justify-end gap-3">
                        {save.isError && <span className="text-sm text-red-400">{save.error.message}</span>}
                        {save.isSuccess && <span className="text-sm text-zinc-400">Saved and applied.</span>}
                        <button className="btn btn-primary" disabled={save.isPending}>
                            {save.isPending ? "Applying…" : "Save"}
                        </button>
                    </div>
                </form>
            )}

            {system && (
                <div className="card mt-6 space-y-1 p-6 text-sm">
                    <h2 className="mb-2 font-semibold">Daemon</h2>
                    <p className="text-zinc-400">
                        mcsd {system.version} on {system.os}/{system.arch}
                    </p>
                    <p className="text-zinc-400">
                        The dashboard address and login token are set in{" "}
                        <code className="break-all text-zinc-200">
                            {system.data_dir}
                            {system.os === "windows" ? "\\" : "/"}config.toml
                        </code>{" "}
                        (restart the daemon after editing it).
                    </p>
                </div>
            )}
        </div>
    );
}
