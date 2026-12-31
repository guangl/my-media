import { AppProviders, createQueryClient } from "../src/AppProviders";
import {
  createMemoryHistory,
  createRootRoute,
  createRouter,
  RouterProvider,
} from "@tanstack/react-router";
import { createRoot } from "react-dom/client";
import { useState } from "react";
import { api } from "../src/api/client";
import "../src/mantine.css";
import "../src/style.css";

// Only the instrumented build contains this entry point. Each case gets a
// fresh router and cache, while Istanbul keeps counters across remounts.
const views = import.meta.glob("../src/features/*/*.tsx", { eager: true });
const root = createRoot(document.getElementById("root"));
const original = { ...api };
let generation = 0;

// Keep the subscription open until the real view cancels it on unmount.
async function* taskStream(tasks, signal) {
  if (tasks === null) throw new Error("扫描连接已中断");
  yield { tasks };
  if (!signal.aborted) {
    await new Promise((resolve) => signal.addEventListener("abort", resolve, { once: true }));
  }
}

function QueueView({ Component }) {
  const [view, setView] = useState({ kind: "subtitle", focus: "all" });
  return (
    <Component
      key={view.kind + ":" + view.focus}
      {...view}
      onChange={(kind, focus) => setView({ kind, focus })}
    />
  );
}

function OverviewView({ Component }) {
  const [inspecting, onInspect] = useState(false);
  return <Component inspecting={inspecting} onInspect={onInspect} />;
}

window.mount = (name, props, replies) => {
  const Component = Object.values(views).find((module) => module[name])?.[name];
  if (!Component) throw new Error(name);
  window.requests = [];
  Object.assign(api, original);
  for (const [method, reply] of Object.entries(replies)) {
    if (method === "watchTasks") {
      api.watchTasks = (_, { signal }) => taskStream(reply, signal);
      continue;
    }
    api[method] = async (input) => {
      window.requests.push([method, input]);
      if (reply === null) throw new Error("服务不可用");
      return reply;
    };
  }
  const client = createQueryClient();
  const done = () => client.invalidateQueries();
  const position = (...values) => window.requests.push(["position", values]);
  const routeTree = createRootRoute({
    component: () => {
      if (name === "BackgroundJobs") return <QueueView Component={Component} />;
      if (name === "Overview") return <OverviewView Component={Component} />;
      return <Component {...props} refresh={done} done={done} position={position} />;
    },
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
