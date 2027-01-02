// An application's own module, as the host's module calls it. The two have
// separate memories, so every byte that crosses is copied here.

const decoder = new TextDecoder();

/** What only a worker job calls. The module itself refuses that on the page. */
const outside = (name) => () => {
  throw new Error(`${name} was called outside a worker job`);
};

export class App {
  /** Load the module at `url`. */
  static async load(url) {
    const response = await fetch(url);
    if (!response.ok) throw new Error(`can't fetch ${url}: ${response.status}`);
    const module = await WebAssembly.compileStreaming(response);
    const job = WebAssembly.Module.imports(module).map(({ name }) => [name, outside(name)]);
    const { exports } = await WebAssembly.instantiate(module, { job: Object.fromEntries(job) });
    return new App(module, exports);
  }

  constructor(module, exports) {
    this.module = module;
    this.exports = exports;
  }

  // Memory moves when it grows, so no view outlives a call.
  read(at, length) {
    return new Uint8Array(this.exports.memory.buffer, at >>> 0, length >>> 0);
  }

  call(name, ...args) {
    let answer;
    try {
      answer = this.exports[name](...args);
    } catch (trap) {
      const reason = decoder.decode(this.read(this.exports.app_fault(), this.exports.app_fault_length()));
      throw reason || String(trap);
    }
    return answer;
  }

  give(bytes) {
    const at = this.call("app_reserve", bytes.length);
    this.read(at, bytes.length).set(bytes);
  }

  /** The last answer. It holds until the next call. */
  take() {
    return this.read(this.exports.app_output(), this.exports.app_output_length());
  }

  turn(name, input, ...args) {
    this.give(input);
    this.call(name, ...args);
    const output = this.take().slice();
    this.call("app_take_log");
    const log = decoder.decode(this.take());
    if (log) console.log(log.trimEnd());
    return output;
  }

  version() {
    return this.call("app_version");
  }

  declarations() {
    return this.turn("app_declarations", new Uint8Array());
  }

  /** Why the grants can't be sealed, or an empty string. */
  grants() {
    return decoder.decode(this.turn("app_grants", new Uint8Array()));
  }

  /** The sealed grants, for the services to keep to. */
  grantTable() {
    return this.turn("app_grant_table", new Uint8Array());
  }

  /** The handles that the program has let go of, eight bytes each. */
  freed() {
    this.call("app_freed");
    return this.take().slice();
  }

  mount(boot) {
    return this.turn("app_mount", boot);
  }

  event(node, handler, payload) {
    return this.turn("app_event", payload, node, handler);
  }

  handles(node, handler, input, count) {
    return this.turn("app_handles", input, node, handler, count);
  }

  collect(id, input, count) {
    this.turn("app_collect", input, id, count);
  }

  settle() {
    return this.turn("app_settle", new Uint8Array());
  }
}
