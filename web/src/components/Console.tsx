import { useEffect, useLayoutEffect, useRef, useState } from "react";

import { consoleUrl, type LogLine } from "~/api/client";

const MAX_LINES = 2000;

function lineClass(l: LogLine): string {
    switch (l.stream) {
        case "sys":
            return "text-sky-400";
        case "in":
            return "text-amber-300";
        case "err":
            return "text-red-400";
    }
    if (/\/(ERROR|FATAL)\]|\bERROR\]:/.test(l.text)) return "text-red-400";
    if (/\/WARN\]|\bWARN\]:/.test(l.text)) return "text-yellow-300";
    return "text-zinc-300";
}

const time = (ts: number) => new Date(ts).toLocaleTimeString();

export function Console({ name, active }: { name: string; active: boolean }) {
    const [lines, setLines] = useState<LogLine[]>([]);
    const [connected, setConnected] = useState(false);
    const [input, setInput] = useState("");
    const [follow, setFollow] = useState(true);
    const box = useRef<HTMLDivElement>(null);
    const ws = useRef<WebSocket | null>(null);
    const history = useRef<string[]>([]);
    const historyIdx = useRef(-1);

    // Connect (and reconnect) per server.
    useEffect(() => {
        let closed = false;
        let retry: ReturnType<typeof setTimeout> | undefined;
        let pending: LogLine[] = [];
        let frame = 0;

        // Batch lines per animation frame: a chatty server can send hundreds a second.
        const flush = () => {
            frame = 0;
            const batch = pending;
            pending = [];
            setLines((prev) => prev.concat(batch).slice(-MAX_LINES));
        };

        const connect = () => {
            const sock = new WebSocket(consoleUrl(name));
            ws.current = sock;
            sock.onopen = () => {
                setConnected(true);
                setLines([]);
            };
            sock.onmessage = (ev) => {
                pending.push(JSON.parse(ev.data as string) as LogLine);
                if (!frame) frame = requestAnimationFrame(flush);
            };
            sock.onclose = () => {
                setConnected(false);
                if (!closed) retry = setTimeout(connect, 2000);
            };
        };
        // Deferred so that React's dev-only mount/unmount/mount (StrictMode) never opens a socket it
        // immediately drops: aborting a websocket mid-handshake makes the Vite dev proxy log errors.
        retry = setTimeout(connect, 0);

        return () => {
            closed = true;
            clearTimeout(retry);
            if (frame) cancelAnimationFrame(frame);
            ws.current?.close();
            ws.current = null;
        };
    }, [name]);

    // Stick to the bottom while following.
    useLayoutEffect(() => {
        if (follow) box.current?.scrollTo({ top: box.current.scrollHeight });
    }, [lines, follow]);

    const onScroll = () => {
        const el = box.current;
        if (el) setFollow(el.scrollTop + el.clientHeight >= el.scrollHeight - 24);
    };

    const send = (e: React.SubmitEvent<HTMLFormElement>) => {
        e.preventDefault();
        const cmd = input.trim();
        const sock = ws.current;
        if (!cmd || !sock || sock.readyState !== WebSocket.OPEN) return;
        sock.send(cmd);
        const past = history.current;
        if (past[past.length - 1] !== cmd) past.push(cmd);
        historyIdx.current = -1;
        setInput("");
        setFollow(true);
    };

    const onKey = (e: React.KeyboardEvent<HTMLInputElement>) => {
        const past = history.current;
        if (!past.length) return;
        if (e.key === "ArrowUp") {
            e.preventDefault();
            const idx = historyIdx.current < 0 ? past.length - 1 : Math.max(0, historyIdx.current - 1);
            historyIdx.current = idx;
            setInput(past[idx]);
        }
        else if (e.key === "ArrowDown") {
            e.preventDefault();
            if (historyIdx.current < 0) return;
            const idx = historyIdx.current + 1;
            if (idx >= past.length) {
                historyIdx.current = -1;
                setInput("");
            }
            else {
                historyIdx.current = idx;
                setInput(past[idx]);
            }
        }
    };

    return (
        <div className="card flex flex-col overflow-hidden">
            <div className="flex items-center justify-between border-b border-zinc-800 px-4 py-2 text-xs text-zinc-400">
                <span className="font-medium tracking-wide uppercase">Console</span>
                <span className="flex items-center gap-3">
                    {!follow && (
                        <button className="text-emerald-400 hover:underline" onClick={() => setFollow(true)}>
                            ↓ follow
                        </button>
                    )}
                    <span className="flex items-center gap-1.5">
                        <span
                            className={`h-1.5 w-1.5 rounded-full ${connected ? "bg-emerald-400" : "animate-pulse bg-red-400"}`}
                        ></span>
                        {connected ? "live" : "reconnecting…"}
                    </span>
                </span>
            </div>
            <div
                ref={box}
                onScroll={onScroll}
                className="h-[28rem] overflow-y-auto bg-black/40 px-4 py-3 font-mono text-[12.5px] leading-relaxed"
            >
                {lines.length === 0 && <p className="text-zinc-600">No output yet.</p>}
                {lines.map((l, i) => (
                    <div key={l.seq || `${l.ts}:${i}`} className={`break-all whitespace-pre-wrap ${lineClass(l)}`}>
                        {l.stream === "sys" && <span className="text-zinc-600">[{time(l.ts)}] mcsd ›&nbsp;</span>}
                        {l.text}
                    </div>
                ))}
            </div>
            <form onSubmit={send} className="flex border-t border-zinc-800">
                <span className="flex items-center pl-4 font-mono text-emerald-500">&gt;</span>
                <input
                    className="flex-1 bg-transparent px-3 py-3 font-mono text-sm outline-none placeholder:text-zinc-600 disabled:opacity-50"
                    placeholder={
                        active ? "Type a command (e.g. say hello, op Steve) — ↑ for history" : "Server is not running"
                    }
                    value={input}
                    onChange={(e) => setInput(e.target.value)}
                    onKeyDown={onKey}
                    disabled={!active}
                    autoComplete="off"
                    spellCheck={false}
                />
            </form>
        </div>
    );
}
