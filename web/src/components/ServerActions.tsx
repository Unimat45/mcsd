import { useMutation, useQueryClient } from "@tanstack/react-query";

import { client, type ServerInfo, unwrap } from "~/api/client";
import { cacheServer } from "~/api/queries";

type Action = "start" | "stop" | "restart" | "kill";

function run(name: string, action: Action): Promise<ServerInfo> {
    // `wait: false` returns right away; the dashboard polls the status instead of holding a request open.
    const params = { path: { name }, query: { wait: false } };
    switch (action) {
        case "start":
            return unwrap(client.POST("/api/servers/{name}/start", { params }));
        case "stop":
            return unwrap(client.POST("/api/servers/{name}/stop", { params }));
        case "restart":
            return unwrap(client.POST("/api/servers/{name}/restart", { params }));
        case "kill":
            return unwrap(client.POST("/api/servers/{name}/kill", { params: { path: { name } } }));
    }
}

export function ServerActions({ server, size = "md" }: { server: ServerInfo; size?: "sm" | "md" }) {
    const qc = useQueryClient();
    const mutation = useMutation({
        mutationFn: (action: Action) => run(server.name, action),
        onSuccess: (s) => cacheServer(qc, s),
    });

    const busy = mutation.isPending ? mutation.variables : null;
    const st = server.status;
    const canStart = st === "stopped" || st === "crashed" || st === "error";
    const canStop = st === "running" || st === "starting" || st === "crashed";
    const pad = size === "sm" ? "!px-2 !py-1 !text-xs" : "";

    const act = (action: Action) => {
        if (action === "kill" && !confirm(`Kill ${server.name}? The world will NOT be saved.`)) return;
        mutation.mutate(action);
    };

    return (
        <div className="flex flex-col items-end gap-1">
            <div className="flex flex-wrap gap-2">
                {canStart && (
                    <button className={`btn btn-primary ${pad}`} disabled={!!busy} onClick={() => act("start")}>
                        {busy === "start" ? "Starting…" : "Start"}
                    </button>
                )}
                {canStop && (
                    <button className={`btn btn-ghost ${pad}`} disabled={!!busy} onClick={() => act("stop")}>
                        {busy === "stop" ? "Stopping…" : "Stop"}
                    </button>
                )}
                {st === "running" && (
                    <button className={`btn btn-ghost ${pad}`} disabled={!!busy} onClick={() => act("restart")}>
                        Restart
                    </button>
                )}
                {(st === "stopping" || st === "starting") && (
                    <button className={`btn btn-danger ${pad}`} disabled={busy === "kill"} onClick={() => act("kill")}>
                        Kill
                    </button>
                )}
            </div>
            {mutation.isError && <p className="max-w-xs text-right text-xs text-red-400">{mutation.error.message}</p>}
        </div>
    );
}
