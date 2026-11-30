import { WsJs } from "./ws-js.js";

async function main(): Promise<void> {
  const ws = await WsJs.boot();
  const source: string = await (await fetch("./ui/App.slint")).text();
  const component: string = await ws.load(source, "ui/App.slint");

  // Tera wala hal - w aur h se Slint ko batana, kyunki WebView ki window Slint ki nahi hai
  function syncSize(): void {
    ws.setLength(component, "w", window.innerWidth);
    ws.setLength(component, "h", window.innerHeight);
    // Saath me window ka size bhi bhej do, taake Slint ki andar wali window bhi badle
    ws.setWindowSize(window.innerWidth, window.innerHeight);
  }

  syncSize();
  // WebView ko signal mile, tab hi set karo, timer nahi
  window.addEventListener("resize", syncSize);

  let clicks = 0;
  ws.on(component, "increment", () => {
    clicks += 1;
    ws.setString(component, "label", `Count: ${clicks}`);
    ws.setString(component, "message", "JS ne click handle kiya");
  });

  const loader = document.getElementById("loader");
  if (loader) {
    loader.classList.add("hide");
    await new Promise((resolve) => setTimeout(resolve, 50));
    loader.remove();
  }

  ws.run();
}

main().catch((err: unknown) => {
  console.error("WS-JS fail:", err);
  document.title = "WS-JS error: " + String(err);
  document.getElementById("loader")?.remove();
});
