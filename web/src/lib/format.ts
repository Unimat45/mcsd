import type { Status } from "~/api/client";

export function fmtBytes(b: number): string {
    if (!b) return "–";
    const gb = b / 1024 ** 3;
    return gb >= 1 ? `${gb.toFixed(1)} GB` : `${Math.round(b / 1024 ** 2)} MB`;
}

/** Whole megabytes, to compare process memory with the MB heap setting. */
export function fmtMB(b: number): string {
    return b ? `${Math.round(b / 1024 ** 2)}` : "–";
}

export function fmtUptime(s: number | null | undefined): string {
    if (s == null) return "–";
    if (s < 60) return `${s}s`;
    if (s < 3600) return `${Math.floor(s / 60)}m ${s % 60}s`;
    if (s < 86400) return `${Math.floor(s / 3600)}h ${Math.floor((s % 3600) / 60)}m`;
    return `${Math.floor(s / 86400)}d ${Math.floor((s % 86400) / 3600)}h`;
}

export const isActive = (s: Status) => s === "starting" || s === "running" || s === "stopping";
