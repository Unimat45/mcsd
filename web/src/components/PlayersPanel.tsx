import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { useEffect, useState } from "react";

import { client, type ServerInfo, unwrap } from "~/api/client";
import { playersQuery, systemQuery } from "~/api/queries";
import type { components } from "~/api/schema";

type Action = components["schemas"]["PlayerAction"];
type ActionKind = Action["action"];

function Head({ name }: { name: string }) {
    return (
        <img
            src={`https://mc-heads.net/avatar/${encodeURIComponent(name)}/24`}
            alt=""
            className="h-6 w-6 shrink-0 rounded"
            loading="lazy"
        />
    );
}

/** Text box + button that submits a player name (or IP). */
function AddForm(props: {
    placeholder: string;
    button: string;
    busy: boolean;
    withReason?: boolean;
    onSubmit: (value: string, reason: string) => void;
}) {
    const [value, setValue] = useState("");
    const [reason, setReason] = useState("");
    return (
        <form
            className="flex flex-wrap gap-2"
            onSubmit={(e) => {
                e.preventDefault();
                if (!value.trim()) return;
                props.onSubmit(value.trim(), reason.trim());
                setValue("");
                setReason("");
            }}
        >
            <input
                className="input max-w-48 flex-1"
                value={value}
                onChange={(e) => setValue(e.target.value)}
                placeholder={props.placeholder}
                spellCheck={false}
            />
            {props.withReason && (
                <input
                    className="input max-w-56 flex-1"
                    value={reason}
                    onChange={(e) => setReason(e.target.value)}
                    placeholder="Reason (optional)"
                    maxLength={200}
                />
            )}
            <button className="btn btn-ghost" disabled={props.busy || !value.trim()}>
                {props.button}
            </button>
        </form>
    );
}

function Row({ name, detail, children }: { name: string; detail?: string; children: React.ReactNode }) {
    return (
        <li className="flex items-center gap-3 py-2">
            <Head name={name} />
            <div className="min-w-0 flex-1">
                <div className="truncate text-sm">{name}</div>
                {detail && <div className="truncate text-xs text-zinc-500">{detail}</div>}
            </div>
            <div className="flex shrink-0 gap-1.5">{children}</div>
        </li>
    );
}

function Section(props: { title: string; hint: string; children: React.ReactNode }) {
    return (
        <div className="card space-y-3 p-6">
            <div>
                <h2 className="font-semibold">{props.title}</h2>
                <p className="mt-1 text-sm text-zinc-400">{props.hint}</p>
            </div>
            {props.children}
        </div>
    );
}

const small = "btn btn-ghost px-2 py-1 text-xs";

export function PlayersPanel({ server }: { server: ServerInfo }) {
    const qc = useQueryClient();
    const { data: view, error } = useQuery(playersQuery(server.name));
    const proxyOn = useQuery(systemQuery()).data?.proxy.enabled ?? false;
    const [notice, setNotice] = useState<{ ok: boolean; text: string } | null>(null);
    // Successes fade out; errors stay until the next action or a click.
    useEffect(() => {
        if (!notice?.ok) return;
        const t = setTimeout(() => setNotice(null), 5000);
        return () => clearTimeout(t);
    }, [notice]);

    const act = useMutation({
        mutationFn: (a: Action) =>
            unwrap(client.POST("/api/servers/{name}/players", { params: { path: { name: server.name } }, body: a })),
        onSuccess: (v, a) => {
            qc.setQueryData(playersQuery(server.name).queryKey, v);
            setNotice({ ok: true, text: done(a) + (v.mode === "live" ? "" : " Applies when the server starts.") });
        },
        onError: (e) => setNotice({ ok: false, text: e.message }),
    });

    const run = (action: ActionKind, target?: { name?: string; ip?: string; reason?: string }) => {
        setNotice(null);
        act.mutate({ action, name: target?.name ?? null, ip: target?.ip ?? null, reason: target?.reason || null });
    };

    if (error) return <div className="card p-6 text-sm text-red-400">{error.message}</div>;
    if (!view) return <div className="card p-6 text-sm text-zinc-500">Loading…</div>;

    const live = view.mode === "live";
    const busy = act.isPending || view.mode === "busy";
    const has = (list: { name: string }[], n: string) => list.some((p) => p.name.toLowerCase() === n.toLowerCase());
    const confirmBan = (name: string) => {
        const reason = prompt(`Ban ${name}? Optional reason shown to them:`, "");
        if (reason === null) return;
        run("ban", { name, reason });
    };

    return (
        <div className="space-y-6">
            <div
                className={`rounded-lg border px-4 py-3 text-sm ${
                    live
                        ? "border-emerald-900 bg-emerald-950/30 text-emerald-200"
                        : view.mode === "busy"
                          ? "border-zinc-800 bg-zinc-900 text-zinc-400"
                          : "border-zinc-800 bg-zinc-900 text-zinc-300"
                }`}
            >
                {live
                    ? "The server is running: changes apply right away."
                    : view.mode === "busy"
                      ? "The server is starting or stopping: wait a moment to make changes."
                      : `The server is stopped: changes are saved and apply when it starts.${
                            view.online_mode ? "" : " It's in offline mode, so players are matched by name only."
                        }`}
            </div>

            {notice && (
                <button
                    role="status"
                    onClick={() => setNotice(null)}
                    className={`fixed right-6 bottom-6 z-50 max-w-sm rounded-lg border px-4 py-3 text-left text-sm shadow-lg ${
                        notice.ok
                            ? "border-zinc-700 bg-zinc-900 text-zinc-200"
                            : "border-red-900 bg-red-950 text-red-200"
                    }`}
                >
                    {notice.text}
                </button>
            )}

            {live && (
                <Section title="Online now" hint="Players connected right now.">
                    {view.online.length === 0 ? (
                        <p className="text-sm text-zinc-500">Nobody is online.</p>
                    ) : (
                        <ul className="divide-y divide-zinc-800">
                            {view.online.map((p) => (
                                <Row key={p} name={p}>
                                    {view.whitelist_enabled && !has(view.whitelist, p) && (
                                        <button
                                            className={small}
                                            disabled={busy}
                                            onClick={() => run("whitelist_add", { name: p })}
                                        >
                                            Whitelist
                                        </button>
                                    )}
                                    {!has(view.ops, p) && (
                                        <button
                                            className={small}
                                            disabled={busy}
                                            onClick={() =>
                                                confirm(`Make ${p} an operator (admin)?`) && run("op", { name: p })
                                            }
                                        >
                                            Make operator
                                        </button>
                                    )}
                                    <button
                                        className={small}
                                        disabled={busy}
                                        onClick={() => {
                                            const reason = prompt(`Kick ${p}? Optional reason:`, "");
                                            if (reason !== null) run("kick", { name: p, reason });
                                        }}
                                    >
                                        Kick
                                    </button>
                                    <button
                                        className={`${small} border-red-900 text-red-300 hover:bg-red-950`}
                                        disabled={busy}
                                        onClick={() => confirmBan(p)}
                                    >
                                        Ban
                                    </button>
                                </Row>
                            ))}
                        </ul>
                    )}
                </Section>
            )}

            <Section
                title="Whitelist"
                hint={
                    view.whitelist_enabled
                        ? "On: only the players below can join."
                        : "Off: anyone can join (unless banned). Turn it on to allow only the players below."
                }
            >
                <div className="flex flex-wrap items-center gap-x-6 gap-y-2 text-sm">
                    <label className="flex items-center gap-2">
                        <input
                            type="checkbox"
                            className="accent-emerald-500"
                            checked={view.whitelist_enabled}
                            disabled={busy}
                            onChange={(e) => run(e.target.checked ? "whitelist_on" : "whitelist_off")}
                        />
                        Whitelist on
                    </label>
                    <label
                        className="flex items-center gap-2"
                        title={live ? "Stop the server to change this" : undefined}
                    >
                        <input
                            type="checkbox"
                            className="accent-emerald-500"
                            checked={view.enforce_whitelist}
                            disabled={busy || live}
                            onChange={(e) => run(e.target.checked ? "enforce_on" : "enforce_off")}
                        />
                        Kick online players who aren't on it
                        {live && <span className="text-xs text-zinc-500">(stop the server to change)</span>}
                    </label>
                </div>
                {view.whitelist.length === 0 ? (
                    <p className="text-sm text-zinc-500">Nobody is on the whitelist yet.</p>
                ) : (
                    <ul className="divide-y divide-zinc-800">
                        {view.whitelist.map((p) => (
                            <Row key={p.uuid || p.name} name={p.name}>
                                <button
                                    className={small}
                                    disabled={busy}
                                    onClick={() => run("whitelist_remove", { name: p.name })}
                                >
                                    Remove
                                </button>
                            </Row>
                        ))}
                    </ul>
                )}
                <AddForm
                    placeholder="Player name"
                    button="Add"
                    busy={busy}
                    onSubmit={(name) => run("whitelist_add", { name })}
                />
            </Section>

            <Section
                title="Operators"
                hint="Admins: they can use every command (/gamemode, /stop, /op…). Only give this to people you trust."
            >
                {view.ops.length === 0 ? (
                    <p className="text-sm text-zinc-500">No operators.</p>
                ) : (
                    <ul className="divide-y divide-zinc-800">
                        {view.ops.map((p) => (
                            <Row key={p.uuid || p.name} name={p.name} detail={`Level ${p.level}`}>
                                <button className={small} disabled={busy} onClick={() => run("deop", { name: p.name })}>
                                    Remove
                                </button>
                            </Row>
                        ))}
                    </ul>
                )}
                <AddForm
                    placeholder="Player name"
                    button="Make operator"
                    busy={busy}
                    onSubmit={(name) => confirm(`Make ${name} an operator (admin)?`) && run("op", { name })}
                />
            </Section>

            <Section title="Bans" hint="Banned players can't join, even if they're on the whitelist.">
                {view.bans.length === 0 ? (
                    <p className="text-sm text-zinc-500">Nobody is banned.</p>
                ) : (
                    <ul className="divide-y divide-zinc-800">
                        {view.bans.map((b) => (
                            <Row
                                key={b.uuid || b.name}
                                name={b.name}
                                detail={[b.reason, b.source && `by ${b.source}`, b.created.slice(0, 10)]
                                    .filter(Boolean)
                                    .join(" · ")}
                            >
                                <button
                                    className={small}
                                    disabled={busy}
                                    onClick={() => run("pardon", { name: b.name })}
                                >
                                    Unban
                                </button>
                            </Row>
                        ))}
                    </ul>
                )}
                <AddForm
                    placeholder="Player name"
                    button="Ban"
                    busy={busy}
                    withReason
                    onSubmit={(name, reason) => run("ban", { name, reason })}
                />

                <h3 className="pt-3 text-sm font-medium text-zinc-300">Banned IP addresses</h3>
                <p className="text-xs text-zinc-500">
                    Blocks everyone connecting from that address, whatever their account.
                    {!proxyOn || server.proxy_protocol
                        ? ""
                        : " Without “real player IPs” turned on, players joining through the mcsd proxy all share one address: an IP ban would block all of them."}
                </p>
                {view.ip_bans.length > 0 && (
                    <ul className="divide-y divide-zinc-800">
                        {view.ip_bans.map((b) => (
                            <li key={b.ip} className="flex items-center gap-3 py-2">
                                <div className="min-w-0 flex-1">
                                    <div className="font-mono text-sm">{b.ip}</div>
                                    <div className="truncate text-xs text-zinc-500">
                                        {[b.reason, b.source && `by ${b.source}`, b.created.slice(0, 10)]
                                            .filter(Boolean)
                                            .join(" · ")}
                                    </div>
                                </div>
                                <button
                                    className={small}
                                    disabled={busy}
                                    onClick={() => run("pardon_ip", { ip: b.ip })}
                                >
                                    Unban
                                </button>
                            </li>
                        ))}
                    </ul>
                )}
                <AddForm
                    placeholder="IP address"
                    button="Ban IP"
                    busy={busy}
                    withReason
                    onSubmit={(ip, reason) => run("ban_ip", { ip, reason })}
                />
            </Section>
        </div>
    );
}

function done(a: Action): string {
    const who = a.name ?? a.ip ?? "";
    switch (a.action) {
        case "whitelist_add":
            return `Added ${who} to the whitelist.`;
        case "whitelist_remove":
            return `Removed ${who} from the whitelist.`;
        case "whitelist_on":
            return "Whitelist turned on.";
        case "whitelist_off":
            return "Whitelist turned off.";
        case "enforce_on":
            return "Players not on the whitelist will be kicked when it's turned on.";
        case "enforce_off":
            return "Whitelist enforcement turned off.";
        case "op":
            return `${who} is now an operator.`;
        case "deop":
            return `${who} is no longer an operator.`;
        case "ban":
            return `Banned ${who}.`;
        case "pardon":
            return `Unbanned ${who}.`;
        case "ban_ip":
            return `Banned IP ${who}.`;
        case "pardon_ip":
            return `Unbanned IP ${who}.`;
        case "kick":
            return `Kicked ${who}.`;
    }
}
