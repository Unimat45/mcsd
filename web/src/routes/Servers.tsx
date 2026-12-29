import { useQuery } from "@tanstack/react-query";
import { Link } from "@tanstack/react-router";

import type { ServerInfo } from "~/api/client";
import { serversQuery } from "~/api/queries";
import { ServerActions } from "~/components/ServerActions";
import { StatusBadge } from "~/components/StatusBadge";
import { fmtMB, fmtUptime, isActive } from "~/lib/format";

const memPct = (s: ServerInfo) => Math.min(100, (s.memory_bytes / (s.memory_mb * 1024 * 1024)) * 100);

export function Servers() {
    const { data: servers, error } = useQuery(serversQuery());

    const running = servers?.filter((s) => s.status === "running").length ?? 0;
    const players = servers?.reduce((n, s) => n + s.players.length, 0) ?? 0;

    return (
        <>
            <div className="mb-8 flex items-end justify-between gap-4">
                <div>
                    <h1 className="text-2xl font-semibold tracking-tight">Servers</h1>
                    {servers && (
                        <p className="mt-1 text-sm text-zinc-400">
                            {servers.length} registered · {running} running · {players} player
                            {players === 1 ? "" : "s"} online
                        </p>
                    )}
                </div>
                <Link to="/servers/new" className="btn btn-primary">
                    + New server
                </Link>
            </div>

            {error && (
                <div className="card mb-6 border-red-900 p-4 text-sm text-red-300">
                    Cannot reach the daemon: {error.message}
                </div>
            )}

            {!servers ? (
                <p className="text-zinc-500">Loading…</p>
            ) : servers.length === 0 ? (
                <div className="card flex flex-col items-center gap-4 p-16 text-center">
                    <span className="grass scale-[2.5]"></span>
                    <h2 className="mt-4 text-lg font-medium">No servers yet</h2>
                    <p className="max-w-sm text-sm text-zinc-400">
                        Create your first server: mcsd downloads the jar, finds or installs the right Java and accepts
                        the EULA for you.
                    </p>
                    <Link to="/servers/new" className="btn btn-primary">
                        Create a server
                    </Link>
                </div>
            ) : (
                <div className="grid gap-4 md:grid-cols-2">
                    {servers.map((s) => (
                        <div
                            key={s.name}
                            className="card flex flex-col gap-4 p-5 transition-colors hover:border-zinc-700"
                        >
                            <div className="flex items-start justify-between gap-3">
                                <Link to="/servers/$name" params={{ name: s.name }} className="min-w-0">
                                    <h2 className="truncate text-lg font-semibold hover:text-emerald-300">{s.name}</h2>
                                    <p className="text-sm text-zinc-400 capitalize">
                                        {s.kind} {s.version} · :{s.port}
                                    </p>
                                </Link>
                                <StatusBadge status={s.status} />
                            </div>

                            {s.status === "installing" && s.progress ? (
                                <p className="truncate text-xs text-violet-300">{s.progress}</p>
                            ) : (
                                (s.status === "error" || s.status === "crashed") &&
                                s.last_error && (
                                    <p className="truncate text-xs text-red-400" title={s.last_error}>
                                        {s.last_error}
                                    </p>
                                )
                            )}

                            <dl className="grid grid-cols-4 gap-3 text-sm">
                                <div>
                                    <dt className="text-xs text-zinc-500">Players</dt>
                                    <dd className="font-medium" title={s.players.join(", ")}>
                                        {isActive(s.status) ? s.players.length : "–"}
                                    </dd>
                                </div>
                                <div>
                                    <dt className="text-xs text-zinc-500">CPU</dt>
                                    <dd className="font-medium">
                                        {isActive(s.status) ? `${s.cpu_percent.toFixed(0)}%` : "–"}
                                    </dd>
                                </div>
                                <div>
                                    <dt className="text-xs text-zinc-500">Uptime</dt>
                                    <dd className="font-medium">{fmtUptime(s.uptime_secs)}</dd>
                                </div>
                                <div>
                                    <dt className="text-xs text-zinc-500">Memory</dt>
                                    <dd className="font-medium">
                                        {s.memory_bytes ? `${fmtMB(s.memory_bytes)} MB` : "–"}
                                    </dd>
                                </div>
                            </dl>
                            <div
                                className="h-1 overflow-hidden rounded-full bg-zinc-800"
                                title={`Process memory vs. ${s.memory_mb} MB heap`}
                            >
                                <div
                                    className="h-full bg-emerald-500 transition-all"
                                    style={{ width: `${memPct(s)}%` }}
                                ></div>
                            </div>

                            <div className="flex items-center justify-between">
                                <Link
                                    to="/servers/$name"
                                    params={{ name: s.name }}
                                    className="text-sm text-zinc-400 hover:text-zinc-200"
                                >
                                    Console →
                                </Link>
                                <ServerActions server={s} size="sm" />
                            </div>
                        </div>
                    ))}
                </div>
            )}
        </>
    );
}
