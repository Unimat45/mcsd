import { type QueryClient, queryOptions } from "@tanstack/react-query";

import { ApiError, client, type Kind, type ServerInfo, unwrap } from "./client";

const POLL_MS = 2000;

const isNotFound = (e: unknown) => e instanceof ApiError && e.status === 404;

export const serversQuery = () =>
    queryOptions({
        queryKey: ["servers"],
        queryFn: () => unwrap(client.GET("/api/servers")),
        refetchInterval: POLL_MS,
    });

export const serverQuery = (name: string) =>
    queryOptions({
        queryKey: ["server", name],
        queryFn: () => unwrap(client.GET("/api/servers/{name}", { params: { path: { name } } })),
        refetchInterval: (query) => (isNotFound(query.state.error) ? false : POLL_MS),
        retry: (count, error) => !isNotFound(error) && count < 2,
    });

export const versionsQuery = (kind: Kind) =>
    queryOptions({
        queryKey: ["versions", kind],
        queryFn: () => unwrap(client.GET("/api/versions/{kind}", { params: { path: { kind } } })),
        staleTime: 5 * 60_000,
    });

/** Looks up newer builds/versions online (the daemon caches the lookups for 10 minutes). */
export const updatesQuery = (name: string) =>
    queryOptions({
        queryKey: ["updates", name],
        queryFn: () => unwrap(client.GET("/api/servers/{name}/updates", { params: { path: { name } } })),
        staleTime: 5 * 60_000,
        retry: false,
    });

/** Whitelist, operators, bans and who's online; polled so joins and console changes show up. */
export const playersQuery = (name: string) =>
    queryOptions({
        queryKey: ["players", name],
        queryFn: () => unwrap(client.GET("/api/servers/{name}/players", { params: { path: { name } } })),
        refetchInterval: 3000,
    });

export const proxySettingsQuery = () =>
    queryOptions({
        queryKey: ["proxy-settings"],
        queryFn: () => unwrap(client.GET("/api/settings/proxy")),
    });

export const systemQuery = () =>
    queryOptions({
        queryKey: ["system"],
        queryFn: () => unwrap(client.GET("/api/system")),
        staleTime: 60_000,
    });

export const javaQuery = () =>
    queryOptions({
        queryKey: ["java"],
        queryFn: () => unwrap(client.GET("/api/java")),
    });

/** Rescans for runtimes instead of reading the daemon's cached list. */
export const rescanJava = () => unwrap(client.GET("/api/java", { params: { query: { refresh: true } } }));

/** Fresh on every mount, and never refetched behind the user's back while they edit. */
export const propertiesQuery = (name: string) =>
    queryOptions({
        queryKey: ["properties", name],
        queryFn: () => unwrap(client.GET("/api/servers/{name}/properties", { params: { path: { name } } })),
        staleTime: Infinity,
        gcTime: 0,
        refetchOnWindowFocus: false,
    });

/** Puts a server returned by an action or an edit into both the list and the detail caches. */
export function cacheServer(qc: QueryClient, server: ServerInfo) {
    qc.setQueryData(["server", server.name], server);
    qc.setQueryData<ServerInfo[]>(["servers"], (list) => list?.map((s) => (s.name === server.name ? server : s)));
}
