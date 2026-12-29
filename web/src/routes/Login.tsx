import { useMutation } from "@tanstack/react-query";
import { useNavigate } from "@tanstack/react-router";
import { useState } from "react";

import { auth, checkToken } from "~/api/client";

export function Login() {
    const navigate = useNavigate();
    const [token, setToken] = useState("");

    const login = useMutation({
        mutationFn: (t: string) => checkToken(t),
        onSuccess: (_, t) => {
            auth.set(t);
            void navigate({ to: "/" });
        },
    });

    const submit = (e: React.SubmitEvent<HTMLFormElement>) => {
        e.preventDefault();
        login.mutate(token.trim());
    };

    return (
        <div className="mx-auto mt-16 max-w-md">
            <form className="card space-y-5 p-8" onSubmit={submit}>
                <div>
                    <h1 className="text-xl font-semibold">Connect to mcsd</h1>
                    <p className="mt-2 text-sm text-zinc-400">
                        Run <code className="rounded bg-zinc-800 px-1.5 py-0.5 text-emerald-300">mcsd dashboard</code>{" "}
                        on the machine running the daemon and paste the token it prints.
                    </p>
                </div>
                <div>
                    <label className="label" htmlFor="token">
                        API token
                    </label>
                    <input
                        id="token"
                        className="input font-mono"
                        type="password"
                        value={token}
                        onChange={(e) => setToken(e.target.value)}
                        autoComplete="current-password"
                    />
                </div>
                {login.isError && <p className="text-sm text-red-400">{login.error.message}</p>}
                <button className="btn btn-primary w-full !py-2" disabled={login.isPending || !token.trim()}>
                    {login.isPending ? "Checking…" : "Log in"}
                </button>
            </form>
        </div>
    );
}
