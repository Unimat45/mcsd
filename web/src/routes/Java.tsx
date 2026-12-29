import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { useState } from "react";

import { client, unwrap } from "~/api/client";
import { javaQuery, rescanJava, systemQuery } from "~/api/queries";

const MAJORS = [25, 21, 17, 11, 8];

export function Java() {
    const qc = useQueryClient();
    const runtimes = useQuery(javaQuery());
    const system = useQuery(systemQuery()).data;
    const [major, setMajor] = useState(21);

    const rescan = useMutation({
        mutationFn: rescanJava,
        onSuccess: (list) => qc.setQueryData(javaQuery().queryKey, list),
    });

    const install = useMutation({
        mutationFn: async () => {
            const rt = await unwrap(client.POST("/api/java/install", { body: { major } }));
            qc.setQueryData(javaQuery().queryKey, await rescanJava());
            return rt;
        },
    });

    const message = install.isPending
        ? `Downloading Java ${major} from Adoptium…`
        : install.isError
          ? `Error: ${install.error.message}`
          : install.isSuccess
            ? `Installed Java ${install.data.version}.`
            : "";

    return (
        <>
            <div className="mb-6 flex items-end justify-between">
                <div>
                    <h1 className="text-2xl font-semibold tracking-tight">Java runtimes</h1>
                    <p className="mt-1 text-sm text-zinc-400">
                        Each server picks the Java version its Minecraft version needs. Missing runtimes are downloaded
                        automatically.
                    </p>
                </div>
                <button className="btn btn-ghost" disabled={rescan.isPending} onClick={() => rescan.mutate()}>
                    Rescan
                </button>
            </div>

            <div className="card overflow-hidden">
                <table className="w-full text-sm">
                    <thead className="border-b border-zinc-800 text-left text-xs text-zinc-500 uppercase">
                        <tr>
                            <th className="px-4 py-3">Version</th>
                            <th className="px-4 py-3">Path</th>
                            <th className="px-4 py-3">Source</th>
                        </tr>
                    </thead>
                    <tbody>
                        {!runtimes.data && (
                            <tr>
                                <td className="px-4 py-3 text-zinc-500" colSpan={3}>
                                    {runtimes.isError ? runtimes.error.message : "Scanning…"}
                                </td>
                            </tr>
                        )}
                        {runtimes.data?.length === 0 && (
                            <tr>
                                <td className="px-4 py-3 text-zinc-500" colSpan={3}>
                                    No Java found. Install one below.
                                </td>
                            </tr>
                        )}
                        {runtimes.data?.map((r) => (
                            <tr key={r.path} className="border-b border-zinc-800/60 last:border-0">
                                <td className="px-4 py-3">
                                    <span className="font-semibold">{r.major}</span>{" "}
                                    <span className="text-zinc-500">({r.version})</span>
                                </td>
                                <td className="px-4 py-3 font-mono text-xs break-all text-zinc-300">{r.path}</td>
                                <td className="px-4 py-3 text-zinc-400">{r.managed ? "mcsd" : "system"}</td>
                            </tr>
                        ))}
                    </tbody>
                </table>
            </div>

            <div className="card mt-6 flex flex-wrap items-end gap-4 p-6">
                <div>
                    <label className="label" htmlFor="major">
                        Install Temurin
                    </label>
                    <select
                        id="major"
                        className="input w-40"
                        value={major}
                        onChange={(e) => setMajor(Number(e.target.value))}
                    >
                        {MAJORS.map((m) => (
                            <option key={m} value={m}>
                                Java {m}
                            </option>
                        ))}
                    </select>
                </div>
                <button className="btn btn-primary" disabled={install.isPending} onClick={() => install.mutate()}>
                    {install.isPending ? "Installing…" : "Install"}
                </button>
                {message && (
                    <p className={`text-sm ${message.startsWith("Error") ? "text-red-400" : "text-zinc-400"}`}>
                        {message}
                    </p>
                )}
            </div>

            {system && (
                <p className="mt-6 text-xs text-zinc-500">
                    mcsd {system.version} · {system.os}/{system.arch} · {system.cpus} CPUs · data in{" "}
                    <span className="font-mono">{system.data_dir}</span>
                </p>
            )}
        </>
    );
}
