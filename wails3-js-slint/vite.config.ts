import { defineConfig, type Plugin } from "vite";
import wails from "@wailsio/runtime/plugins/vite";

// Slint file save hote hi full reload karne wala plugin
function slintReload(): Plugin {
  return {
    name: "ws-js-slint-reload",
    configureServer(server) {
      // Vite ko batao ke .slint files ko bhi watch karo
      server.watcher.add("**/*.slint");

      server.watcher.on("change", (file) => {
        if (file.endsWith(".slint")) {
          console.log(`[slint] ${file} badla, reload kar raha hoon...`);
          // Poori window ko reload karo, kyunki Slint WASM me dobara load hoga
          server.ws.send({ type: "full-reload" });
        }
      });
    },
  };
}

// https://vitejs.dev/config/
export default defineConfig({
  server: {
    host: "127.0.0.1",
    port: Number(process.env.WAILS_VITE_PORT) || 9245,
    strictPort: true,
  },
  plugins: [
    wails("./bindings"),
    slintReload(),
  ],
  // Vite ko batao ke .slint aur .wasm bhi assets hain, inko ignore mat karo
  assetsInclude: ["**/*.slint", "**/*.wasm"],
  // Slint file ko dev server se fetch karne ke liye, usko public jaisa serve karo
  publicDir: "public",
});
