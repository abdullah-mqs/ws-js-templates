// WS-JS wrapper: Go bridge ke typed methods ka TypeScript version.
// Raw wasm functions ko seedha mat chhuo, sirf ye class use karo.
import init, * as core from "./web/pkg/ws_js_core.js";
import type { InitOutput } from "./web/pkg/ws_js_core.js";

// Slint ke tags - yehi tags Rust wale lib.rs me bhi hain
export type SlintTag =
  | "string"
  | "int"
  | "float"
  | "bool"
  | "color"
  | "length"
  | "angle"
  | "duration"
  | "struct"
  | "array"
  | "enum"
  | "void";

// JS se jo values aa sakti hain
export type PlainValue =
  | string
  | number
  | boolean
  | null
  | PlainValue[]
  | { [key: string]: PlainValue };

export type Tagged = { t: SlintTag; v: PlainValue };
export type CallbackHandler = (args: PlainValue[]) => void;

// Plain JS value se Slint tag pehchanta hai (Go ke tagFor jaisa).
export function infer(value: PlainValue): SlintTag {
  if (Array.isArray(value)) return "array";
  switch (typeof value) {
    case "string":
      return "string";
    case "boolean":
      return "bool";
    case "number":
      return Number.isInteger(value) ? "int" : "float";
    case "object":
      return value === null ? "void" : "struct";
    default:
      throw new TypeError(
        `type ${typeof value} Slint value mein nahi badla ja sakta`
      );
  }
}

const wire = (tag: SlintTag, value: PlainValue): string =>
  JSON.stringify({ t: tag, v: value } as Tagged);

const unwrap = <T = PlainValue>(raw: string): T => {
  const parsed = JSON.parse(raw) as Tagged;
  return parsed.v as T;
};

// ---------------------------------------------------------------------------
// Slint imports: App.slint se shuru karke relative imports fetch karta hai
// ---------------------------------------------------------------------------

// Comments hata kar imports dhoondta hai, taake comment wali import ignore ho.
function stripComments(src: string): string {
  return src.replace(/\/\*[\s\S]*?\*\//g, "").replace(/\/\/.*$/gm, "");
}

function dirOf(p: string): string {
  return p.includes("/") ? p.slice(0, p.lastIndexOf("/")) : "";
}

function joinPath(dir: string, rel: string): string {
  const out: string[] = [];
  for (const part of (dir ? dir + "/" + rel : rel).split("/")) {
    if (part === "" || part === ".") continue;
    if (part === "..") out.pop();
    else out.push(part);
  }
  return out.join("/");
}

// Return: { "ui/App.slint": "...", "ui/style/Theme.slint": "..." }
export async function collectSlintFiles(
  entryPath: string,
  entrySource: string
): Promise<Record<string, string>> {
  const files: Record<string, string> = {};
  const seen = new Set<string>([entryPath]);
  const queue: [string, string][] = [[entryPath, entrySource]];
  const importRe = /import\s+(?:[^;]*?\s+from\s+)?["']([^"']+\.slint)["']/g;

  while (queue.length > 0) {
    const [path, source] = queue.shift()!;
    files[path] = source;
    for (const m of stripComments(source).matchAll(importRe)) {
      const spec = m[1];
      if (spec.startsWith("std-widgets") || spec.startsWith("@")) continue; // built-in
      const target = joinPath(dirOf(path), spec);
      if (seen.has(target)) continue;
      seen.add(target);
      const res = await fetch("./" + target);
      if (!res.ok) {
        throw new Error(
          `import '${spec}' (${path} se) nahi mila: HTTP ${res.status}`
        );
      }
      queue.push([target, await res.text()]);
    }
  }
  return files;
}

export class WsJs {
  static async boot(): Promise<WsJs> {
    await init();
    core.init_panic_hook();
    return new WsJs();
  }

  // Lifecycle: App.slint aur uski saari imports load karta hai
  async load(source: string, path = "app.slint"): Promise<string> {
    const files = await collectSlintFiles(path, source);
    return core.load_slint(source, path, JSON.stringify(files));
  }
  run(): void {
    core.run_ui();
  }
  quit(): void {
    core.quit_ui();
  }

  // Window
  setWindowTitle(title: string): void {
    core.window_set_title(title);
  }
  setWindowSize(width: number, height: number): void {
    core.window_set_size(width, height);
  }

  // Root setters (typed, Go ke jaise)
  setString(c: string, n: string, v: string): void {
    core.set_property(c, n, wire("string", v));
  }
  setInt(c: string, n: string, v: number): void {
    core.set_property(c, n, wire("int", v));
  }
  setFloat(c: string, n: string, v: number): void {
    core.set_property(c, n, wire("float", v));
  }
  setBool(c: string, n: string, v: boolean): void {
    core.set_property(c, n, wire("bool", v));
  }
  setColor(c: string, n: string, v: string): void {
    core.set_property(c, n, wire("color", v));
  }
  setLength(c: string, n: string, v: number): void {
    core.set_property(c, n, wire("length", v));
  }
  setAngle(c: string, n: string, v: number): void {
    core.set_property(c, n, wire("angle", v));
  }
  setDuration(c: string, n: string, v: number): void {
    core.set_property(c, n, wire("duration", v));
  }
  setStruct(c: string, n: string, v: Record<string, PlainValue>): void {
    core.set_property(c, n, wire("struct", v));
  }
  setArray(c: string, n: string, v: PlainValue[]): void {
    core.set_property(c, n, wire("array", v));
  }
  setEnum(c: string, n: string, v: string): void {
    core.set_property(c, n, wire("enum", v));
  }

  // Root getter (JSON parse ke baad type sahi hota hai, isliye ek hi get kaafi hai)
  get<T = PlainValue>(c: string, n: string): T {
    return unwrap<T>(core.get_property(c, n));
  }

  // Globals ("Global.property")
  setGlobal(name: string, value: PlainValue): void {
    core.set_global_property(name, wire(infer(value), value));
  }
  setGlobalEnum(name: string, value: string): void {
    core.set_global_property(name, wire("enum", value));
  }
  getGlobal<T = PlainValue>(name: string): T {
    return unwrap<T>(core.get_global_property(name));
  }

  // Callbacks: handler ko plain args ka array milta hai
  on(c: string, n: string, handler: CallbackHandler): void {
    core.on_callback(c, n, (argsJson: string) => {
      const args = JSON.parse(argsJson) as PlainValue[];
      handler(args);
    });
  }

  // Slint function call (Go -> Slint). args plain JS values hain.
  invoke<T = PlainValue>(c: string, n: string, args: PlainValue[] = []): T {
    const tagged: Tagged[] = args.map((a) => ({ t: infer(a), v: a }));
    return unwrap<T>(core.invoke_method(c, n, JSON.stringify(tagged)));
  }

  // Event (Go -> Slint, ek argument ke saath)
  emit(event: string, value: PlainValue = null): void {
    core.emit_event(event, wire(infer(value), value));
  }

  // Models (lists)
  modelPush(m: string, item: PlainValue): void {
    core.model_push(m, wire(infer(item), item));
  }
  modelSet(m: string, index: number, item: PlainValue): void {
    core.model_set(m, index, wire(infer(item), item));
  }
  modelGet<T = PlainValue>(m: string, index: number): T {
    return unwrap<T>(core.model_get(m, index));
  }
  modelRemove(m: string, index: number): void {
    core.model_remove(m, index);
  }
  modelClear(m: string): void {
    core.model_clear(m);
  }
  modelLen(m: string): number {
    return core.model_len(m);
  }

  // Note: setImage abhi nahi hai. Browser mein file system nahi hota, image bytes se load karni hongi.
}

export type { InitOutput };

