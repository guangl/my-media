// Local fixture for tests/profile_browser.py. Never imported by the application.
import { create, toBinary } from "@bufbuild/protobuf";
import { createServer } from "vite";
import react from "@vitejs/plugin-react";

const components = {
  Setup: ["main", '"Setup"'],
  Connection: ["section", '"Connection"'],
  Tasks: ["", '"tasks"'],
  StackDetail: ["", '"detail"'],
};
const server = await createServer({
  configFile: false,
  server: { host: "127.0.0.1", port: 0 },
  plugins: [
    {
      name: "measure-react-commits",
      enforce: "pre",
      configureServer: fixture,
      transform(code, id) {
        const name = id.match(/\/features\/(?:setup|tasks)\/(\w+)\.tsx$/)?.[1];
        if (!Object.hasOwn(components, name)) return;
        const [tag, label] = components[name];
        const render = code.lastIndexOf("\n  return ");
        const start = code.indexOf("<" + tag, render);
        const close = "</" + tag + ">";
        const end = code.lastIndexOf(close);
        if (render < 0 || start < 0 || end < start) throw new Error("Missing JSX in " + name);
        return `import { Profiler } from "react";
          ${code.slice(0, render)}
          window.commits.push([${label} + ".render"]);
          ${code.slice(render, start)}
          <Profiler id={${label}} onRender={(id,phase)=>window.commits.push([id,phase])}>
          ${code.slice(start, end + close.length)}
          </Profiler>${code.slice(end + close.length)}`;
      },
    },
    react(),
  ],
});

const { WatchTasksResponseSchema: schema } = await server.ssrLoadModule(
  "/src/gen/mymedia/v1/system_pb.ts",
);
const streams = new Set();
function fixture(server) {
  server.middlewares.use("/mymedia.v1.SystemService", (req, res) => {
    if (req.url === "/GetStatus") {
      res.writeHead(200, { "Content-Type": "application/proto" });
      return res.end();
    }
    if (req.url !== "/WatchTasks") return res.writeHead(404).end();
    res.writeHead(200, { "Content-Type": "application/connect+proto" });
    res.flushHeaders();
    streams.add(res);
    res.on("close", () => streams.delete(res));
  });

  server.middlewares.use("/fixture", (req, res) => {
    if (req.method !== "POST" || streams.size !== 1) return res.writeHead(409).end();
    const [stream] = streams;
    if (req.url === "/disconnect") {
      stream.destroy();
    } else {
      const [files, status, other] = req.url.slice(1).split("/");
      const task = (id, library, count, state) => ({
        id,
        library,
        files: Number(count),
        status: state,
        updated: new Date(1700000000000 + Number(count)).toISOString(),
      });
      const body = toBinary(
        schema,
        create(schema, {
          tasks: [task("a", "电影", files, status), task("b", "番剧", other, "running")],
        }),
      );
      const header = Buffer.alloc(5);
      header.writeUInt32BE(body.length, 1);
      stream.write(Buffer.concat([header, body]));
    }
    res.end();
  });
}
await server.listen();
// Finish cold Vite transforms before Playwright starts timing form interactions.
const client = server.environments.client;
await client.transformRequest("/src/main.tsx");
await client.waitForRequestsIdle();
console.log(server.resolvedUrls.local[0]);
