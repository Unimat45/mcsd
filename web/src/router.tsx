import { createRootRoute, createRoute, createRouter, redirect } from "@tanstack/react-router";

import { auth } from "~/api/client";
import { Java } from "~/routes/Java";
import { Login } from "~/routes/Login";
import { NewServer } from "~/routes/NewServer";
import { Root } from "~/routes/Root";
import { ServerDetail } from "~/routes/ServerDetail";
import { Servers } from "~/routes/Servers";
import { Settings } from "~/routes/Settings";

const rootRoute = createRootRoute({
    component: Root,
    // Everything but the login page needs a token.
    beforeLoad: ({ location }) => {
        if (!auth.token && location.pathname !== "/login") throw redirect({ to: "/login" });
    },
});

const indexRoute = createRoute({ getParentRoute: () => rootRoute, path: "/", component: Servers });
const loginRoute = createRoute({ getParentRoute: () => rootRoute, path: "/login", component: Login });
const javaRoute = createRoute({ getParentRoute: () => rootRoute, path: "/java", component: Java });
const settingsRoute = createRoute({ getParentRoute: () => rootRoute, path: "/settings", component: Settings });
const newServerRoute = createRoute({ getParentRoute: () => rootRoute, path: "/servers/new", component: NewServer });
const serverRoute = createRoute({
    getParentRoute: () => rootRoute,
    path: "/servers/$name",
    component: function ServerRoute() {
        const { name } = serverRoute.useParams();
        return <ServerDetail name={name} />;
    },
});

const routeTree = rootRoute.addChildren([
    indexRoute,
    loginRoute,
    javaRoute,
    settingsRoute,
    newServerRoute,
    serverRoute,
]);

export const router = createRouter({ routeTree, defaultPreload: "intent" });

declare module "@tanstack/react-router" {
    interface Register {
        router: typeof router;
    }
}
