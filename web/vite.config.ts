import tailwindcss from "@tailwindcss/vite";
import react from "@vitejs/plugin-react";
import { fileURLToPath } from "node:url";
import { createLogger, defineConfig } from "vite";

// `bun run dev` proxies the API to a running daemon.
const daemon = process.env.MCSD_URL ?? "http://127.0.0.1:8765";

// A browser closing the console websocket (tab closed, page left) aborts the proxied connection, and
// Vite logs that as an error with a stack trace. It is expected, so drop it and keep real errors.
const logger = createLogger();
const logError = logger.error.bind(logger);
logger.error = (msg, options) => {
    if (/ws proxy[\s\S]*(ECONNABORTED|ECONNRESET|EPIPE)/.test(msg)) return;
    logError(msg, options);
};

export default defineConfig({
    customLogger: logger,
    plugins: [react(), tailwindcss()],
    resolve: {
        alias: { "~": fileURLToPath(new URL("./src", import.meta.url)) },
    },
    build: {
        // The daemon embeds this folder (rust-embed) and serves index.html for every non-API route.
        outDir: "build",
        emptyOutDir: true,
    },
    server: {
        proxy: {
            "/api": { target: daemon, ws: true, changeOrigin: true },
        },
    },
});
