import createClient, { type Middleware } from "openapi-fetch";

import type { components, paths } from "./schema";

type Schemas = components["schemas"];

export type ServerInfo = Schemas["ServerInfo"];
export type Status = Schemas["Status"];
export type Kind = Schemas["ServerKind"];
export type LogLine = Schemas["LogLine"];
export type PropertiesView = Schemas["PropertiesView"];
export type JavaRuntime = Schemas["JavaRuntime"];
export type SystemInfo = Schemas["SystemInfo"];

const TOKEN_KEY = "mcsd.token";

export const auth = {
    get token(): string | null {
        return localStorage.getItem(TOKEN_KEY);
    },
    set(token: string) {
        localStorage.setItem(TOKEN_KEY, token.trim());
    },
    clear() {
        localStorage.removeItem(TOKEN_KEY);
    },
};

/** `mcsd dashboard` prints a URL with `#token=...`: store it and clean the URL. */
export function captureTokenFromHash() {
    const m = location.hash.match(/token=([^&]+)/);
    if (m) {
        auth.set(decodeURIComponent(m[1]));
        history.replaceState(history.state, "", location.pathname + location.search);
    }
}

export class ApiError extends Error {
    status: number;
    constructor(status: number, message: string) {
        super(message);
        this.status = status;
    }
}

let onUnauthorized: () => void = () => undefined;

/** Called after a 401 (the stored token was cleared): the app sends the user to the login page. */
export function setUnauthorizedHandler(handler: () => void) {
    onUnauthorized = handler;
}

const middleware: Middleware = {
    onRequest({ request }) {
        request.headers.set("Authorization", `Bearer ${auth.token ?? ""}`);
        return request;
    },
    onResponse({ response }) {
        if (response.status === 401) {
            auth.clear();
            onUnauthorized();
        }
    },
};

/** Typed client: paths, params, bodies and responses all come from the generated OpenAPI schema. */
export const client = createClient<paths>({ baseUrl: location.origin });
client.use(middleware);

interface Result<T> {
    data?: T;
    error?: Schemas["ErrorBody"] | string;
    response: Response;
}

/** Resolves with the response body, or throws an `ApiError` carrying the server's message. */
export async function unwrap<T>(request: Promise<Result<T>>): Promise<T> {
    const { data, error, response } = await request;
    if (error !== undefined || !response.ok) {
        const message = typeof error === "string" ? error : error?.error;
        throw new ApiError(response.status, message || response.statusText);
    }
    return data as T;
}

/** Checks a token without touching the stored one or triggering the 401 redirect. */
export async function checkToken(token: string): Promise<void> {
    const res = await fetch("/api/servers", { headers: { Authorization: `Bearer ${token}` } });
    if (!res.ok) {
        const body = (await res.json().catch(() => null)) as Schemas["ErrorBody"] | null;
        throw new ApiError(res.status, body?.error ?? res.statusText);
    }
}

export function consoleUrl(name: string): string {
    const proto = location.protocol === "https:" ? "wss" : "ws";
    const token = encodeURIComponent(auth.token ?? "");
    return `${proto}://${location.host}/api/servers/${encodeURIComponent(name)}/console?token=${token}`;
}
