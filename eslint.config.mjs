// @ts-check
import eslint from "@eslint/js";
import prettier from "eslint-plugin-prettier/recommended";
import { defineConfig } from "eslint/config";
import svelte from "eslint-plugin-svelte";
// typescript-eslint (and svelte-check) need TypeScript's JS API, which TS 7 doesn't ship.
// package.json aliases `typescript` to @typescript/typescript6 for those tools, while the
// root `tsc` comes from @typescript/native = TS 7. Drop the alias once typescript-eslint
// supports the TS 7.1 API.
import tseslint from "typescript-eslint";

export default defineConfig(
    {
        ignores: [
            // Rust build output
            "target/**",
            // SvelteKit build output and generated files
            "web/build/**",
            "web/.svelte-kit/**",
            // Local dev data dir
            ".dev/**",
            // Temporary compiled files
            "**/*.ts.build-*.mjs",

            // Config files at the root of the project
            "*.js",
            "*.cjs",
            "*.mjs",
        ],
    },
    eslint.configs.recommended,
    ...tseslint.configs.recommended,
    ...svelte.configs.recommended,
    {
        files: ["**/*.svelte", "**/*.svelte.ts", "**/*.svelte.js"],
        languageOptions: {
            parserOptions: {
                // Lets `<script lang="ts">` be parsed as TypeScript
                parser: tseslint.parser,
                extraFileExtensions: [".svelte"],
            },
        },
    },
    {
        languageOptions: {
            parserOptions: {
                warnOnUnsupportedTypeScriptVersion: false,
                sourceType: "module",
                ecmaVersion: "latest",
            },
        },
    },
    {
        rules: {
            "arrow-spacing": [
                "warn",
                {
                    before: true,
                    after: true,
                },
            ],
            "comma-dangle": ["error", "always-multiline"],
            "comma-spacing": "error",
            "comma-style": "error",
            curly: ["error", "multi-line", "consistent"],
            "dot-location": ["error", "property"],
            "handle-callback-err": "off",
            indent: ["error", 4],
            "keyword-spacing": "error",
            "max-nested-callbacks": [
                "error",
                {
                    max: 4,
                },
            ],
            "max-statements-per-line": [
                "error",
                {
                    max: 2,
                },
            ],
            "no-console": "error",
            "no-empty-function": "error",
            "no-floating-decimal": "error",
            "no-inline-comments": "error",
            "no-lonely-if": "error",
            "no-multi-spaces": "error",
            "no-multiple-empty-lines": [
                "error",
                {
                    max: 2,
                    maxEOF: 1,
                    maxBOF: 0,
                },
            ],
            "no-shadow": [
                "error",
                {
                    allow: ["err", "resolve", "reject"],
                },
            ],
            "no-trailing-spaces": ["error"],
            "no-var": "error",
            "object-curly-spacing": ["error", "always"],
            "prefer-const": "error",
            quotes: ["error", "double"],
            semi: ["error", "always"],
            "space-before-blocks": "error",
            "space-before-function-paren": [
                "error",
                {
                    anonymous: "never",
                    named: "never",
                    asyncArrow: "always",
                },
            ],
            "space-in-parens": "error",
            "space-infix-ops": "error",
            "space-unary-ops": "error",
            "spaced-comment": "error",
            yoda: "error",
            "@typescript-eslint/no-misused-promises": "off",
            "@typescript-eslint/no-unused-vars": "warn",
            "@typescript-eslint/no-namespace": "off",
        },
    },
    prettier,
    ...svelte.configs.prettier,
    {
        rules: {
            "brace-style": [
                "error",
                "stroustrup",
                {
                    allowSingleLine: true,
                },
            ],
        },
    },
    {
        files: ["**/*.svelte", "**/*.svelte.ts", "**/*.svelte.js"],
        rules: {
            // TypeScript (svelte-check) already reports undefined names, and this rule doesn't know browser globals
            "no-undef": "off",
            // Rune-aware version: `let { a } = $props()` is a binding the compiler manages
            "prefer-const": "off",
            "svelte/prefer-const": "error",
        },
    },
    {
        rules: {
            // The dashboard is served from the site root, so there is no base path to resolve
            "svelte/no-navigation-without-resolve": "off",
        },
    },
);
