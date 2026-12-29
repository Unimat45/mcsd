// @ts-check
import eslint from "@eslint/js";
import prettier from "eslint-plugin-prettier/recommended";
import reactHooks from "eslint-plugin-react-hooks";
import reactRefresh from "eslint-plugin-react-refresh";
import { defineConfig } from "eslint/config";
// typescript-eslint needs TypeScript's JS API, which TS 7 doesn't ship. package.json aliases
// `typescript` to @typescript/typescript6 for tools like this one, while `tsc` (bun run check)
// comes from @typescript/native = TS 7. Drop the alias once typescript-eslint supports the
// TS 7.1 API.
import tseslint from "typescript-eslint";

export default defineConfig(
    {
        ignores: [
            // Rust build output
            "target/**",
            // Dashboard build output
            "web/build/**",
            // Generated from web/openapi.json (`just api`)
            "web/src/api/schema.d.ts",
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
    {
        files: ["web/**/*.{ts,tsx}"],
        extends: [reactHooks.configs.flat.recommended, reactRefresh.configs.vite],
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
);
