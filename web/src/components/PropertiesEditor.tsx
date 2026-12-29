import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { useState } from "react";

import { client, type PropertiesView, unwrap } from "~/api/client";
import { propertiesQuery } from "~/api/queries";
import { KNOWN_KEYS, type PropDef, PROPERTY_GROUPS, validate } from "~/lib/properties";

const defs = new Map<string, PropDef>(PROPERTY_GROUPS.flatMap((g) => g.props.map((p) => [p.key, p] as const)));

/** Unsaved changes. They belong to one loaded `base`: fresh data from the server throws them away. */
interface Draft {
    base: PropertiesView | undefined;
    edits: Record<string, string>;
    removed: string[];
    rawText: string;
}

const freshDraft = (base: PropertiesView | undefined): Draft => ({
    base,
    edits: {},
    removed: [],
    rawText: base?.raw ?? "",
});

type Mode = "form" | "raw";
type Message = { kind: "ok" | "error"; text: string };

function Field({
    def,
    value,
    changed,
    error,
    onChange,
}: {
    def: PropDef;
    value: string;
    changed: boolean;
    error?: string;
    onChange: (value: string) => void;
}) {
    const id = `prop-${def.key}`;
    return (
        <div className="flex flex-col gap-1">
            <label className="flex items-center gap-1.5 text-xs font-medium text-zinc-400" htmlFor={id}>
                {changed && <span className="h-1.5 w-1.5 rounded-full bg-amber-400" title="Modified"></span>}
                {def.label}
                <code className="ml-auto font-normal text-zinc-600">{def.key}</code>
            </label>
            {def.type === "bool" ? (
                <label className="flex h-9 cursor-pointer items-center gap-2 text-sm">
                    <input
                        id={id}
                        type="checkbox"
                        className="peer sr-only"
                        checked={value === "true"}
                        onChange={(e) => onChange(String(e.target.checked))}
                    />
                    <span className="relative h-5 w-9 rounded-full bg-zinc-700 transition-colors peer-checked:bg-emerald-600 after:absolute after:top-0.5 after:left-0.5 after:h-4 after:w-4 after:rounded-full after:bg-white after:transition-transform peer-checked:after:translate-x-4"></span>
                    <span className="text-zinc-400">{value === "true" ? "On" : "Off"}</span>
                </label>
            ) : def.type === "enum" ? (
                <select id={id} className="input" value={value} onChange={(e) => onChange(e.target.value)}>
                    {!def.options?.includes(value) && <option value={value}>{value || "(empty)"}</option>}
                    {(def.options ?? []).map((opt) => (
                        <option key={opt} value={opt}>
                            {opt}
                        </option>
                    ))}
                </select>
            ) : (
                <input
                    id={id}
                    className={`input ${def.type === "int" ? "" : "font-mono"} ${error ? "!border-red-500" : ""}`}
                    type={def.type === "secret" ? "password" : def.type === "int" ? "number" : "text"}
                    min={def.min}
                    max={def.max}
                    value={value}
                    placeholder={def.default ? `default: ${def.default}` : ""}
                    autoComplete={def.type === "secret" ? "new-password" : "off"}
                    onChange={(e) => onChange(e.target.value)}
                />
            )}
            {error ? (
                <p className="text-xs text-red-400">{error}</p>
            ) : (
                def.help && <p className="text-xs text-zinc-500">{def.help}</p>
            )}
        </div>
    );
}

export function PropertiesEditor({ name, running }: { name: string; running: boolean }) {
    const qc = useQueryClient();
    const query = useQuery(propertiesQuery(name));
    const view = query.data;

    const [stored, setStored] = useState<Draft>(() => freshDraft(view));
    const draft = stored.base === view ? stored : freshDraft(view);
    const { edits, removed, rawText } = draft;
    const change = (f: (d: Draft) => Draft) => setStored(f(draft));

    const [mode, setMode] = useState<Mode>("form");
    const [filter, setFilter] = useState("");
    const [newKey, setNewKey] = useState("");
    const [newValue, setNewValue] = useState("");
    const [message, setMessage] = useState<Message | null>(null);
    const [pendingRestart, setPendingRestart] = useState(false);

    const original: Record<string, string> = Object.fromEntries((view?.entries ?? []).map((e) => [e.key, e.value]));
    const base = (key: string) => (key in original ? original[key] : (defs.get(key)?.default ?? ""));
    const valueOf = (key: string) => edits[key] ?? base(key);
    const isChanged = (key: string) => key in edits || removed.includes(key);

    const setValue = (key: string, value: string) => {
        const next = { ...edits };
        if (value === base(key)) delete next[key];
        else next[key] = value;
        change((d) => ({ ...d, edits: next }));
    };

    const removeKey = (key: string) => {
        const next = { ...edits };
        delete next[key];
        change((d) => ({
            ...d,
            edits: next,
            removed: key in original && !removed.includes(key) ? [...removed, key] : removed,
        }));
    };

    const addKey = (e: React.SubmitEvent<HTMLFormElement>) => {
        e.preventDefault();
        const key = newKey.trim();
        if (!key) return;
        change((d) => ({ ...d, removed: removed.filter((k) => k !== key), edits: { ...edits, [key]: newValue } }));
        setNewKey("");
        setNewValue("");
    };

    const matches = (key: string, label = "") => {
        const q = filter.trim().toLowerCase();
        return !q || key.toLowerCase().includes(q) || label.toLowerCase().includes(q);
    };

    // After the first start Minecraft writes every key it supports, so hide
    // catalog keys this version doesn't have (e.g. ones moved to game rules).
    const groups = PROPERTY_GROUPS.map((g) => ({
        title: g.title,
        props: g.props.filter((p) => (!view?.generated || p.key in original) && matches(p.key, p.label)),
    })).filter((g) => g.props.length);
    const otherKeys = [...Object.keys(original), ...Object.keys(edits).filter((k) => !(k in original))].filter(
        (k) => !KNOWN_KEYS.has(k) && matches(k),
    );
    const errors: Record<string, string> = {};
    for (const [k, v] of Object.entries(edits)) {
        const err = validate(defs.get(k), v);
        if (err) errors[k] = err;
    }
    const changeCount = Object.keys(edits).length + removed.length;
    const rawDirty = !!view && rawText !== view.raw;
    const newKeyValid = /^[^\s=:#!\\]{1,128}$/.test(newKey.trim());

    const save = useMutation({
        mutationFn: (): Promise<PropertiesView> => {
            const params = { path: { name } };
            return mode === "raw"
                ? unwrap(client.PUT("/api/servers/{name}/properties", { params, body: { raw: rawText } }))
                : unwrap(
                      client.PATCH("/api/servers/{name}/properties", { params, body: { set: edits, remove: removed } }),
                  );
        },
        onSuccess: (v) => {
            qc.setQueryData(propertiesQuery(name).queryKey, v);
            setPendingRestart(v.restart_required);
            setMessage({ kind: "ok", text: v.restart_required ? "Saved. Restart the server to apply." : "Saved." });
        },
        onError: (e) => setMessage({ kind: "error", text: e.message }),
    });

    const restart = useMutation({
        mutationFn: () =>
            unwrap(client.POST("/api/servers/{name}/restart", { params: { path: { name }, query: { wait: false } } })),
        onSuccess: () => {
            setPendingRestart(false);
            setMessage({ kind: "ok", text: "Restarting…" });
        },
        onError: (e) => setMessage({ kind: "error", text: e.message }),
    });

    const discard = () => {
        setStored(freshDraft(view));
        setMessage(null);
    };

    const reload = async () => {
        const result = await query.refetch();
        setStored(freshDraft(result.data));
        setMessage(null);
    };

    const switchMode = (m: Mode) => {
        if (m === mode) return;
        const dirty = mode === "form" ? changeCount > 0 : rawDirty;
        if (dirty && !confirm("Discard unsaved changes?")) return;
        discard();
        setMode(m);
    };

    return (
        <div className="card">
            <div className="flex flex-wrap items-center gap-3 border-b border-zinc-800 px-5 py-3">
                <h2 className="font-semibold">server.properties</h2>
                <div className="flex rounded-lg border border-zinc-700 p-0.5 text-xs">
                    {(
                        [
                            ["form", "Form"],
                            ["raw", "Raw file"],
                        ] as const
                    ).map(([m, label]) => (
                        <button
                            key={m}
                            className={`rounded-md px-2.5 py-1 ${mode === m ? "bg-zinc-700 text-white" : "text-zinc-400 hover:text-zinc-200"}`}
                            onClick={() => switchMode(m)}
                        >
                            {label}
                        </button>
                    ))}
                </div>
                {mode === "form" && (
                    <input
                        className="input ml-auto !w-56 !py-1.5"
                        placeholder="Filter properties…"
                        value={filter}
                        onChange={(e) => setFilter(e.target.value)}
                    />
                )}
                <button className={`btn btn-ghost !py-1 text-xs ${mode === "form" ? "" : "ml-auto"}`} onClick={reload}>
                    Reload
                </button>
            </div>

            {query.isError ? (
                <p className="p-5 text-sm text-red-400">{query.error.message}</p>
            ) : !view ? (
                <p className="p-5 text-sm text-zinc-500">Loading…</p>
            ) : (
                <>
                    {!view.generated && (
                        <p className="mx-5 mt-4 rounded-lg border border-sky-900 bg-sky-950/40 p-3 text-sm text-sky-200">
                            Minecraft writes the full file the first time the server starts. Values you set now are kept
                            and used on that first start.
                        </p>
                    )}

                    {mode === "form" ? (
                        <div className="space-y-8 p-5">
                            {groups.map((group) => (
                                <section key={group.title}>
                                    <h3 className="mb-3 text-xs font-semibold tracking-wide text-zinc-500 uppercase">
                                        {group.title}
                                    </h3>
                                    <div className="grid gap-x-6 gap-y-4 sm:grid-cols-2 lg:grid-cols-3">
                                        {group.props.map((def) => (
                                            <Field
                                                key={def.key}
                                                def={def}
                                                value={valueOf(def.key)}
                                                changed={isChanged(def.key)}
                                                error={errors[def.key]}
                                                onChange={(v) => setValue(def.key, v)}
                                            />
                                        ))}
                                    </div>
                                </section>
                            ))}

                            <section>
                                <h3 className="mb-3 text-xs font-semibold tracking-wide text-zinc-500 uppercase">
                                    Other properties
                                </h3>
                                {otherKeys.length > 0 ? (
                                    <div className="divide-y divide-zinc-800 rounded-lg border border-zinc-800">
                                        {otherKeys.map((key) => {
                                            const gone = removed.includes(key);
                                            return (
                                                <div key={key} className="flex items-center gap-3 px-3 py-2">
                                                    <code
                                                        className={`w-72 shrink-0 truncate text-xs ${gone ? "text-zinc-600 line-through" : "text-zinc-300"}`}
                                                        title={key}
                                                    >
                                                        {isChanged(key) && !gone && (
                                                            <span className="mr-1 inline-block h-1.5 w-1.5 rounded-full bg-amber-400"></span>
                                                        )}
                                                        {key}
                                                    </code>
                                                    <input
                                                        className="input !py-1.5 font-mono"
                                                        value={valueOf(key)}
                                                        disabled={gone}
                                                        onChange={(e) => setValue(key, e.target.value)}
                                                    />
                                                    {gone ? (
                                                        <button
                                                            className="text-xs text-zinc-400 hover:text-zinc-200"
                                                            onClick={() =>
                                                                change((d) => ({
                                                                    ...d,
                                                                    removed: removed.filter((k) => k !== key),
                                                                }))
                                                            }
                                                        >
                                                            Undo
                                                        </button>
                                                    ) : (
                                                        <button
                                                            className="px-1 text-zinc-500 hover:text-red-400"
                                                            title="Remove"
                                                            onClick={() => removeKey(key)}
                                                        >
                                                            ✕
                                                        </button>
                                                    )}
                                                </div>
                                            );
                                        })}
                                    </div>
                                ) : (
                                    !filter && <p className="text-sm text-zinc-500">No other properties.</p>
                                )}
                                {!filter && (
                                    <form className="mt-3 flex gap-2" onSubmit={addKey}>
                                        <input
                                            className="input !w-72 !py-1.5 font-mono"
                                            placeholder="new-property"
                                            value={newKey}
                                            onChange={(e) => setNewKey(e.target.value)}
                                        />
                                        <input
                                            className="input !py-1.5 font-mono"
                                            placeholder="value"
                                            value={newValue}
                                            onChange={(e) => setNewValue(e.target.value)}
                                        />
                                        <button className="btn btn-ghost shrink-0" disabled={!newKeyValid}>
                                            Add
                                        </button>
                                    </form>
                                )}
                            </section>
                        </div>
                    ) : (
                        <div className="p-5">
                            <textarea
                                className="input h-[32rem] font-mono text-xs leading-relaxed"
                                value={rawText}
                                onChange={(e) => change((d) => ({ ...d, rawText: e.target.value }))}
                                spellCheck={false}
                                placeholder="key=value, one per line"
                            />
                            <p className="mt-2 text-xs text-zinc-500">
                                Saved as-is, except non-ASCII characters, which are stored as \uXXXX escapes so every
                                Minecraft version reads them correctly.
                            </p>
                        </div>
                    )}

                    <div className="sticky bottom-0 flex flex-wrap items-center justify-end gap-3 rounded-b-xl border-t border-zinc-800 bg-zinc-900/95 px-5 py-3 backdrop-blur">
                        {message && (
                            <span
                                className={`mr-auto text-sm ${message.kind === "error" ? "text-red-400" : "text-zinc-300"}`}
                            >
                                {message.text}
                            </span>
                        )}
                        {pendingRestart && running && (
                            <button className="btn btn-ghost" onClick={() => restart.mutate()}>
                                Restart now
                            </button>
                        )}
                        {mode === "form" ? (
                            <>
                                <button
                                    className="btn btn-ghost"
                                    disabled={!changeCount || save.isPending}
                                    onClick={discard}
                                >
                                    Discard
                                </button>
                                <button
                                    className="btn btn-primary"
                                    disabled={!changeCount || save.isPending || Object.keys(errors).length > 0}
                                    onClick={() => save.mutate()}
                                >
                                    {save.isPending
                                        ? "Saving…"
                                        : changeCount
                                          ? `Save ${changeCount} change${changeCount === 1 ? "" : "s"}`
                                          : "No changes"}
                                </button>
                            </>
                        ) : (
                            <>
                                <button
                                    className="btn btn-ghost"
                                    disabled={!rawDirty || save.isPending}
                                    onClick={discard}
                                >
                                    Discard
                                </button>
                                <button
                                    className="btn btn-primary"
                                    disabled={!rawDirty || save.isPending}
                                    onClick={() => save.mutate()}
                                >
                                    {save.isPending ? "Saving…" : "Save file"}
                                </button>
                            </>
                        )}
                    </div>
                </>
            )}
        </div>
    );
}
