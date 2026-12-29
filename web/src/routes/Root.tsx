import { Link, Outlet, useNavigate, useRouterState } from "@tanstack/react-router";

import { auth } from "~/api/client";

const nav = [
    { to: "/", label: "Servers" },
    { to: "/java", label: "Java" },
    { to: "/settings", label: "Settings" },
] as const;

export function Root() {
    const navigate = useNavigate();
    const pathname = useRouterState({ select: (s) => s.location.pathname });

    const isCurrent = (to: string) =>
        to === "/" ? pathname === "/" || pathname.startsWith("/servers") : pathname.startsWith(to);

    const logout = () => {
        auth.clear();
        void navigate({ to: "/login" });
    };

    return (
        <div className="min-h-screen">
            <header className="sticky top-0 z-10 border-b border-zinc-800 bg-zinc-950/80 backdrop-blur">
                <div className="mx-auto flex h-14 max-w-6xl items-center gap-8 px-4">
                    <Link to="/" className="flex items-center gap-2 font-semibold tracking-tight">
                        <span className="grass"></span> mcsd
                    </Link>
                    {pathname !== "/login" && (
                        <>
                            <nav className="flex gap-5 text-sm">
                                {nav.map((item) => (
                                    <Link
                                        key={item.to}
                                        to={item.to}
                                        className={
                                            isCurrent(item.to) ? "text-white" : "text-zinc-400 hover:text-zinc-200"
                                        }
                                    >
                                        {item.label}
                                    </Link>
                                ))}
                            </nav>
                            <button className="ml-auto text-sm text-zinc-400 hover:text-zinc-200" onClick={logout}>
                                Log out
                            </button>
                        </>
                    )}
                </div>
            </header>
            <main className="mx-auto max-w-6xl px-4 py-8">
                <Outlet />
            </main>
        </div>
    );
}
