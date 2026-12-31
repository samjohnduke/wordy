import type { EventEmitter } from "node:events";
import { type IncomingMessage, request as httpRequest, type ServerResponse } from "node:http";
import { connect, type Socket } from "node:net";
import { cloudflare } from "@cloudflare/vite-plugin";
import { reactRouter } from "@react-router/dev/vite";
import { defineConfig, type Plugin } from "vite";

const SITE = process.env.WORDY_SITE_URL ?? "http://localhost:8787";

// In production both Workers share one hostname and the site answers everything outside `/app`.
const SITE_PATHS =
  /^\/(?:$|(?:api|login|logout|device|download|changelog|changelog\.xml|account|invite|_astro|fonts|parties|favicon\.svg|icon-\d+\.png)(?:[/?]|$))/;

// The Cloudflare plugin answers every WebSocket, and every request in preview, before `proxy` can.
const forwardToSite = (): Plugin => {
  const { hostname, port, host } = new URL(SITE);
  // The site only accepts requests from its own origin.
  const relabel = (request: IncomingMessage) => ({ ...request.headers, host, origin: SITE });

  const forward = (request: IncomingMessage, response: ServerResponse) => {
    const { method, url: path } = request;
    const upstream = httpRequest(
      { hostname, port, method, path, headers: relabel(request) },
      (answer) => {
        response.writeHead(answer.statusCode!, answer.headers);
        answer.pipe(response);
      },
    );
    upstream.on("error", () => {
      if (!response.headersSent) response.writeHead(502);
      response.end(`Start the site on ${SITE} first.`);
    });
    request.pipe(upstream);
  };

  const forwardSocket = (request: IncomingMessage, socket: Socket, head: Buffer) => {
    const upstream = connect(Number(port), hostname, () => {
      const headers = Object.entries(relabel(request)).map((pair) => pair.join(": "));
      upstream.write(`GET ${request.url} HTTP/1.1\r\n${headers.join("\r\n")}\r\n\r\n`);
      upstream.write(head);
      upstream.pipe(socket).pipe(upstream);
    });
    upstream.on("error", () => socket.destroy());
    socket.on("error", () => upstream.destroy());
  };

  const configure = ({ httpServer }: { httpServer: { emit: EventEmitter["emit"] } | null }) => {
    if (!httpServer) return;
    const emit = httpServer.emit.bind(httpServer);
    httpServer.emit = (event: string | symbol, ...args: unknown[]) => {
      const request = args[0] as IncomingMessage;
      const forwards = event === "request" || event === "upgrade";
      if (!forwards || !SITE_PATHS.test(request.url ?? "")) return emit(event, ...args);
      if (event === "request") forward(request, args[1] as ServerResponse);
      else forwardSocket(request, args[1] as Socket, args[2] as Buffer);
      return true;
    };
  };
  return {
    name: "wordy:forward-to-site",
    configureServer: configure as Plugin["configureServer"],
    configurePreviewServer: configure as Plugin["configurePreviewServer"],
  };
};

export default defineConfig({
  plugins: [forwardToSite(), cloudflare({ viteEnvironment: { name: "ssr" } }), reactRouter()],
  resolve: {
    // Vite can't load the default entry's direct wasm import; the `web` build takes a URL instead.
    alias: [{ find: /^loro-crdt$/, replacement: "loro-crdt/web" }],
  },
  define: { __BUILT_AT__: Date.now() },
  // Assets are served by this Worker, whose route only covers `/app*`.
  build: { assetsDir: "app/assets", target: "es2022" },
  optimizeDeps: { exclude: ["loro-crdt"] },
  // Only the shared protocol, because the site's folder also holds its local secrets.
  server: { fs: { allow: [".", "../site/src/server/rooms", "../crates/wordy-app/themes"] } },
});
