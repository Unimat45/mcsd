import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { RouterProvider } from "@tanstack/react-router";
import { StrictMode } from "react";
import { createRoot } from "react-dom/client";

import { captureTokenFromHash, setUnauthorizedHandler } from "~/api/client";
import { router } from "~/router";

import "./index.css";

const queryClient = new QueryClient({ defaultOptions: { queries: { retry: 1 } } });

captureTokenFromHash();
setUnauthorizedHandler(() => void router.navigate({ to: "/login" }));

createRoot(document.getElementById("root")!).render(
    <StrictMode>
        <QueryClientProvider client={queryClient}>
            <RouterProvider router={router} />
        </QueryClientProvider>
    </StrictMode>,
);
