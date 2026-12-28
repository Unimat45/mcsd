import adapter from "@sveltejs/adapter-static";
import { sveltekit } from "@sveltejs/kit/vite";
import { vitePreprocess } from "@sveltejs/vite-plugin-svelte";
import tailwindcss from "@tailwindcss/vite";
import { defineConfig } from "vite";

// `npm run dev` proxies the API to a running daemon.
const daemon = process.env.MCSD_URL ?? "http://127.0.0.1:8765";

export default defineConfig({
    plugins: [
        tailwindcss(),
        sveltekit({
            preprocess: vitePreprocess(),
            adapter: adapter({ fallback: "index.html" }),
            // Kit 3 no longer provides `$lib`; this also feeds the paths in the generated tsconfig.
            alias: { $lib: "src/lib" },
        }),
    ],
    server: {
        proxy: {
            "/api": { target: daemon, ws: true, changeOrigin: true },
        },
    },
});
