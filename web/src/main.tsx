import { createRoot } from "react-dom/client";
import { MantineProvider } from "@mantine/core";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { createRouter, RouterProvider } from "@tanstack/react-router";
import { routeTree } from "./routeTree.gen";
import "@mantine/core/styles.css";
import "./style.css";

const router = createRouter({ routeTree });
const client = new QueryClient({ defaultOptions: { queries: { staleTime: 15000, retry: false } } });
createRoot(document.getElementById("root")!).render(
  <MantineProvider
    theme={{ primaryColor: "cyan", defaultRadius: "md", fontFamily: "inherit" }}
    forceColorScheme="dark"
  >
    <QueryClientProvider client={client}>
      <RouterProvider router={router} />
    </QueryClientProvider>
  </MantineProvider>,
);
