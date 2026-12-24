import { AppProviders, createQueryClient } from "../src/AppProviders";
import {
  createMemoryHistory,
  createRootRoute,
  createRouter,
  RouterProvider,
} from "@tanstack/react-router";
import { createRoot } from "react-dom/client";
import { api } from "../src/api/client";
import { installValidation } from "../src/validation";
import "@mantine/core/styles.css";
import "../src/style.css";

// Only the instrumented build contains this entry point. Each case gets a
// fresh router and cache, while Istanbul keeps counters across remounts.
const views = import.meta.glob("../src/features/*/*.tsx", { eager: true });
const root = createRoot(document.getElementById("root"));
const original = { ...api };
let generation = 0;
installValidation();
window.mount = (name, props, replies) => {
  const Component = Object.values(views).find((module) => module[name])?.[name];
  if (!Component) throw new Error(name);
  window.requests = [];
  Object.assign(api, original);
  for (const [method, reply] of Object.entries(replies)) {
    api[method] = async (input) => {
      window.requests.push([method, input]);
      if (reply === null) throw new Error("服务不可用");
      return reply;
    };
  }
  const client = createQueryClient();
  const done = () => client.invalidateQueries();
  const routeTree = createRootRoute({
    component: () => <Component {...props} refresh={done} done={done} />,
  });
  const router = createRouter({
    routeTree,
    history: createMemoryHistory({ initialEntries: ["/"] }),
  });
  root.render(
    <AppProviders key={++generation} client={client}>
      <RouterProvider router={router} />
    </AppProviders>,
  );
};
