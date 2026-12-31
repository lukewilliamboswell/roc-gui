// A web worker, which runs one job of the application after the other. Each
// gets a fresh instance of the application's module, so nothing of one is left
// for the next.
//
// A job waits in the middle of a call. With WebAssembly's promise integration
// the browser sets its stack aside. Without it the web worker itself sleeps,
// which browsers allow only to pages that are isolated from other sites. Where
// neither is possible, a job that waits ends with the answer for an
// unavailable service.

import { assetUrl } from "./assets.mjs";

const decoder = new TextDecoder();
const reader = new FileReaderSync();
const canSuspend = "Suspending" in WebAssembly;
const canSleep = globalThis.crossOriginIsolated === true;

/** Updates and bytes that the page may have to read before a job waits. */
const MOST_UPDATES = 256;
const MOST_BYTES = 65_536;

let module;
/** The media types of the files that the application ships, by their paths. */
let assets;
/** When the application started, on the clock that all its workers share. */
let started;
/** What the page has read, as two sums that wrap at 32 bits. */
let read;
/** Goes on with the job that waits for the page. */
let resume;

const clock = () => performance.timeOrigin + performance.now();

function imports(job) {
  let exports;
  const bytes = (at, length) => new Uint8Array(exports.memory.buffer, at >>> 0, length >>> 0);
  let updates = 0;
  let size = 0;
  /** The file that the job asked for last. */
  let asset;
  // All of these sums wrap at 32 bits, and so do their differences.
  const ahead = (sent, at) => (sent - Atomics.load(read, at)) | 0;
  const isFull = () => ahead(updates, 0) >= MOST_UPDATES || ahead(size, 1) >= MOST_BYTES;

  const suspend = {
    wait: (ms) =>
      new Promise((done) => {
        // A timer counts to 2^31 at most.
        const next = (left) => {
          const step = Math.min(left, 2 ** 31 - 1);
          setTimeout(() => (left > step ? next(left - step) : done(0)), step);
        };
        next(ms);
      }),
    room: async () => {
      while (isFull()) await new Promise((done) => (resume = done));
      return 0;
    },
  };
  const sleep = {
    wait: (ms) => {
      Atomics.wait(new Int32Array(new SharedArrayBuffer(4)), 0, 0, ms);
      return 0;
    },
    room: () => {
      while (isFull()) {
        const seen = Atomics.load(read, 0);
        if (isFull()) Atomics.wait(read, 0, seen);
      }
      return 0;
    },
  };
  const never = { wait: () => 1, room: () => (isFull() ? 1 : 0) };
  const how = canSuspend ? suspend : canSleep ? sleep : never;
  const waits = (f) => (canSuspend ? new WebAssembly.Suspending(f) : f);

  return {
    use: (instance) => (exports = instance.exports),
    job: {
      job_wait: waits(how.wait),
      job_now: () => Date.now(),
      job_elapsed: () => Math.max(0, clock() - started),
      job_random: (at, length) => void crypto.getRandomValues(bytes(at, length)),
      job_emit: waits((at, length) => {
        const update = bytes(at, length).slice();
        updates = (updates + 1) | 0;
        size = (size + length) | 0;
        postMessage({ update }, [update.buffer]);
        return how.room();
      }),
      job_report: (done, total) => postMessage({ done, total }),
      job_read: (file, start, at, length) => {
        try {
          const part = job.files[file].slice(start, start + length);
          const found = new Uint8Array(reader.readAsArrayBuffer(part));
          if (found.length !== length) return 1;
          bytes(at, length).set(found);
          return 0;
        } catch {
          // The file changed or went since the person gave it.
          return 1;
        }
      },
      job_asset: (at, length) => {
        const path = decoder.decode(bytes(at, length));
        if (!assets.has(path)) return -1;
        // A web worker may wait for this, and so the job needs no other way to.
        const request = new XMLHttpRequest();
        request.open("GET", assetUrl(path), false);
        request.responseType = "arraybuffer";
        try {
          request.send();
        } catch {
          return -2;
        }
        if (!request.response || request.status < 200 || request.status > 299) return -2;
        const mime = new TextEncoder().encode(`${assets.get(path)}\0`);
        asset = new Uint8Array(mime.length + request.response.byteLength);
        asset.set(mime);
        asset.set(new Uint8Array(request.response), mime.length);
        return asset.length;
      },
      job_take_asset: (at) => {
        bytes(at, asset.length).set(asset);
        asset = undefined;
      },
      job_say: (at, length) => console.error(`roc-gui: worker task ${job.task}: ${decoder.decode(bytes(at, length))}`),
    },
  };
}

async function run(job) {
  read = canSleep ? new Int32Array(job.read) : new Int32Array(2);
  const { use, ...host } = imports(job);
  let instance;
  try {
    instance = await WebAssembly.instantiate(module, host);
  } catch (error) {
    if (!(error instanceof RangeError)) throw error;
    // The browser reserves much address space for each instance, and keeps it
    // for a while after the job. The page makes room and tries again.
    postMessage({ again: job.order }, [job.order.buffer]);
    return;
  }
  use(instance);
  const { exports } = instance;
  const text = (at, length) => decoder.decode(new Uint8Array(exports.memory.buffer, at >>> 0, length >>> 0));
  const log = () => {
    exports.app_take_log();
    const said = text(exports.app_output(), exports.app_output_length());
    if (said) console.log(said.trimEnd());
  };
  try {
    exports.app_version();
    // Memory moves when it grows, so a view of it comes after the call.
    const at = exports.app_reserve(job.order.length) >>> 0;
    new Uint8Array(exports.memory.buffer, at, job.order.length).set(job.order);
    await (canSuspend ? WebAssembly.promising(exports.app_work)() : exports.app_work());
    const output = new Uint8Array(exports.memory.buffer, exports.app_output(), exports.app_output_length()).slice();
    log();
    postMessage({ output }, [output.buffer]);
  } catch (trap) {
    const failure = exports.app_failure();
    if (!failure) {
      const reason = text(exports.app_fault(), exports.app_fault_length()) || String(trap);
      console.error(`roc-gui: worker task ${job.task} stopped: ${reason}`);
    }
    postMessage({ failure });
  }
}

onmessage = ({ data }) => {
  if (data.module) ({ module, assets, started } = data);
  if (data.order) run(data).catch((error) => postMessage({ failure: 7, reason: String(error) }));
  if (data.took) {
    Atomics.add(read, 0, data.took[0]);
    Atomics.add(read, 1, data.took[1]);
    resume?.();
  }
};
