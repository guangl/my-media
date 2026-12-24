import { createRoot } from "react-dom/client";
import { createRouter, RouterProvider } from "@tanstack/react-router";
import { AppProviders, createQueryClient } from "./AppProviders";
import { installValidation } from "./validation";
import { routeTree } from "./routeTree.gen";
import "@mantine/core/styles.css";
import "./style.css";

installValidation();
const router = createRouter({ routeTree });
const client = createQueryClient();
createRoot(document.getElementById("root")!).render(
  <AppProviders client={client}>
    <RouterProvider router={router} />
  </AppProviders>,
);
