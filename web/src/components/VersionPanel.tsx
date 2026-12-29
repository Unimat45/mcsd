import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { useEffect, useState } from "react";

import { client, type ServerInfo, unwrap } from "~/api/client";
import { cacheServer, updatesQuery, versionsQuery } from "~/api/queries";
import { isActive } from "~/lib/format";

/** "1.21.10" > "1.21.9": numeric, like the daemon's `version_key`. */
function compareVersions(a: string, b: string): number {
    const pa = a.split(/[.-]/).map((p) => Number(p) || 0);
    const pb = b.split(/[.-]/).map((p) => Number(p) || 0);
    for (let i = 0; i < Math.max(pa.length, pb.length); i++) {
        const d = (pa[i] ?? 0) - (pb[i] ?? 0);
        if (d !== 0) return d;
    }
    return 0;
}

const kindLabel = { paper: "Paper", vanilla: "Vanilla", fabric: "Fabric", custom: "Custom" } as const;

/** Custom servers: mcsd can't download their jar, but their Minecraft version decides the Java version. */
function CustomVersion({ server }: { server: ServerInfo }) {
    const qc = useQueryClient();
    const [version, setVersion] = useState(server.version);
    const stopped = !isActive(server.status) && server.status !== "installing";
    const save = useMutation({
        mutationFn: () =>
            unwrap(
                client.PATCH("/api/servers/{name}", {
                    params: { path: { name: server.name } },
                    body: { version: version.trim() },
                }),
            ),
        onSuccess: (s) => cacheServer(qc, s),
    });
    return (
        <div className="card space-y-3 p-6 text-sm">
            <h2 className="font-semibold">Version</h2>
            <p className="text-zinc-400">
                Custom servers bring their own jar, so mcsd can't download updates for them. To update, stop the server
                and replace <span className="font-mono text-zinc-200">{server.jar}</span> in:
            </p>
            <p className="font-mono text-xs break-all text-zinc-200">{server.dir}</p>
            <div>
                <label className="label" htmlFor="cver">
                    Minecraft version of the jar
                </label>
                <div className="flex gap-2">
                    <input
                        id="cver"
                        className="input max-w-56"
                        value={version}
                        onChange={(e) => {
                            save.reset();
                            setVersion(e.target.value);
                        }}
                        disabled={!stopped}
                    />
                    <button
                        className="btn btn-ghost"
                        disabled={!stopped || save.isPending || version.trim() === server.version || !version.trim()}
                        onClick={() => save.mutate()}
                    >
                        Save
                    </button>
                </div>
                <p className="mt-1 text-xs text-zinc-500">
                    {stopped
                        ? "Change it after replacing the jar: mcsd uses it to pick the right Java version."
                        : "Stop the server to change it."}
                </p>
                {save.isError && <p className="mt-1 text-red-400">{save.error.message}</p>}
            </div>
        </div>
    );
}

export function VersionPanel({ server }: { server: ServerInfo }) {
    const qc = useQueryClient();
    const custom = server.kind === "custom";
    const updates = useQuery({ ...updatesQuery(server.name), enabled: !custom });
    const versions = useQuery({ ...versionsQuery(server.kind), enabled: !custom }).data ?? [];
    const [target, setTarget] = useState("");

    // A finished update changes the installed build or version: look again.
    useEffect(() => {
        void qc.invalidateQueries({ queryKey: updatesQuery(server.name).queryKey });
    }, [qc, server.name, server.version, server.build]);

    const update = useMutation({
        mutationFn: (version?: string) =>
            unwrap(
                client.POST("/api/servers/{name}/update", {
                    params: { path: { name: server.name } },
                    body: { version },
                }),
            ),
        onSuccess: (s) => cacheServer(qc, s),
    });

    if (custom) return <CustomVersion server={server} />;

    const info = updates.data;
    const installing = server.status === "installing";
    const busy = installing || update.isPending;
    const restartNote = isActive(server.status)
        ? " The server stops and starts again: players online are disconnected for a moment."
        : "";
    const chosen = target || info?.newer_versions[0] || server.version;
    const direction = compareVersions(chosen, server.version);

    const updateBuild = () => {
        if (
            !confirm(
                `Install ${info?.latest_build ? `build ${info.latest_build}` : "the latest build"} of ${server.version}?${restartNote}`,
            )
        )
            return;
        update.mutate(undefined);
    };

    const redownload = () => {
        if (!confirm(`Download ${server.version} again? World and settings are kept.${restartNote}`)) return;
        update.mutate(undefined);
    };

    const switchVersion = () => {
        const warning =
            direction > 0
                ? `Switch to ${chosen}? The world is upgraded when the server starts and older versions can't open it afterwards. Make a backup first.`
                : `Go BACK to ${chosen}? Older versions usually can't read a newer world: it may be damaged. Only do this with a backup or a new world.`;
        if (!confirm(warning + restartNote)) return;
        update.mutate(chosen);
    };

    return (
        <div className="grid gap-6 lg:grid-cols-2">
            <div className="card space-y-4 p-6">
                <div>
                    <h2 className="font-semibold">Installed</h2>
                    <p className="mt-2 text-lg">
                        {kindLabel[server.kind]} {server.version}
                        {server.kind !== "vanilla" && (
                            <span className="ml-2 text-sm text-zinc-400">
                                {server.kind === "fabric" ? "loader" : "build"} {server.build ?? "unknown"}
                            </span>
                        )}
                    </p>
                </div>

                {installing ? (
                    <p className="text-sm text-violet-300">Installing… {server.progress ?? ""}</p>
                ) : updates.isPending ? (
                    <p className="text-sm text-zinc-500">Checking for updates…</p>
                ) : updates.isError ? (
                    <p className="text-sm text-red-400">Couldn't check for updates: {updates.error.message}</p>
                ) : info?.build_update ? (
                    <div className="space-y-3">
                        <p className="text-sm text-emerald-300">
                            {server.kind === "fabric" ? "Loader" : "Build"} {info.latest_build} is available
                            {server.build ? "" : " (the installed one is unknown)"}: fixes for {server.version}, same
                            Minecraft version. Your world and settings are kept.
                        </p>
                        <button className="btn btn-primary" disabled={busy} onClick={updateBuild}>
                            Update to {server.kind === "fabric" ? "loader" : "build"} {info.latest_build}
                        </button>
                    </div>
                ) : (
                    <div className="space-y-3">
                        <p className="text-sm text-zinc-400">
                            {server.kind === "vanilla"
                                ? "Vanilla has a single build per Minecraft version."
                                : "✓ This is the latest build."}
                        </p>
                        <button className="btn btn-ghost" disabled={busy} onClick={redownload}>
                            Download again
                        </button>
                        <p className="text-xs text-zinc-500">Useful if the jar got damaged or deleted.</p>
                    </div>
                )}
                {restartNote && !installing && <p className="text-xs text-zinc-500">{restartNote.trim()}</p>}
            </div>

            <div className="card space-y-4 p-6">
                <div>
                    <h2 className="font-semibold">Minecraft version</h2>
                    <p className="mt-1 text-sm text-zinc-400">
                        {info && info.newer_versions.length > 0
                            ? `${info.newer_versions.length} newer version${info.newer_versions.length > 1 ? "s" : ""}: ${info.newer_versions[0]} is the latest.`
                            : info
                              ? "You are on the latest Minecraft version."
                              : "Switch this server to another Minecraft version."}
                    </p>
                </div>
                <div className="flex flex-wrap gap-2">
                    <select
                        className="input max-w-56"
                        value={chosen}
                        onChange={(e) => setTarget(e.target.value)}
                        disabled={busy || versions.length === 0}
                    >
                        {versions.map((v) => (
                            <option key={v} value={v}>
                                {v}
                                {v === server.version ? " (installed)" : ""}
                            </option>
                        ))}
                    </select>
                    <button className="btn btn-ghost" disabled={busy || direction === 0} onClick={switchVersion}>
                        Switch to {chosen}
                    </button>
                </div>
                {direction > 0 && (
                    <p className="rounded-lg border border-amber-900 bg-amber-950/40 p-3 text-sm text-amber-200">
                        Your world is upgraded to {chosen} when the server starts, and older versions can't open it
                        afterwards. Plugins and mods may need updating too. Back up the server folder first.
                    </p>
                )}
                {direction < 0 && (
                    <p className="rounded-lg border border-red-900 bg-red-950/40 p-3 text-sm text-red-300">
                        {chosen} is older than the installed version. Going back usually damages the world: only do it
                        with a backup or a new world.
                    </p>
                )}
                {update.isError && <p className="text-sm text-red-400">{update.error.message}</p>}
            </div>
        </div>
    );
}
