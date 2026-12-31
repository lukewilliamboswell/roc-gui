// The page's side of worker jobs: a web worker for each job that runs, and a
// queue for those that wait for one.

/** A job that waits holds its web worker, so there may be many more of them
 * than the machine has cores. */
const MOST_AT_ONCE = 32;
/** Why a job has no result, as `roc_gui_workers::question::class` numbers it. */
const OUT_OF_MEMORY = 3;
const CRASH = 4;
const NO_WORKER = 7;
/** How often a job is tried again when there is no memory for it. */
const MOST_TRIES = 20;
/** Web workers that are kept for the next job. */
const MOST_IDLE = 4;

export class Jobs {
  /**
   * @param {WebAssembly.Module} module the application's
   * @param {Map<string, string>} assets the media types of the files that it
   *   ships, by their paths
   */
  constructor(module, assets) {
    this.setup = { module, assets, started: performance.timeOrigin + performance.now() };
    this.idle = [];
    this.waiting = [];
    this.running = new Map();
  }

  /** How many jobs wait for a web worker. */
  get queued() {
    return this.waiting.length;
  }

  /** Start a job soon. `told` hears of its updates, its reports and, once, of
   * its end. */
  start(id, task, order, files, told) {
    this.waiting.push({ id, task, order, files, told, tries: 0 });
    this.next();
  }

  next() {
    while (this.waiting.length && this.running.size < MOST_AT_ONCE) {
      const job = this.waiting.shift();
      const { id, task, order, files, told } = job;
      const worker = this.idle.pop() ?? this.open();
      const read = globalThis.crossOriginIsolated ? new SharedArrayBuffer(8) : null;
      this.running.set(id, { worker, read });
      const end = (failure, output) => {
        this.release(id, worker);
        told.ended(failure, output);
      };
      worker.onmessage = ({ data }) => {
        if (data.update) told.updated(data.update);
        else if (data.output) end(0, data.output);
        else if (data.again) this.again({ ...job, order: data.again, tries: job.tries + 1 });
        else if ("failure" in data) {
          if (data.reason) console.error(`roc-gui: worker task ${task}: ${data.reason}`);
          // A trap that nobody explained is a crash.
          end(data.failure || CRASH, new Uint8Array());
        } else told.reported(data.done, data.total);
      };
      worker.onerror = (event) => {
        event.preventDefault();
        console.error(`roc-gui: a web worker can't run ${task}: ${event.message ?? "it did not load"}`);
        this.stop(id);
        told.ended(NO_WORKER, new Uint8Array());
      };
      worker.postMessage({ task, order, files, read }, [order.buffer]);
    }
  }

  /** Try a job again once the web workers that do nothing have given their
   * memory back. */
  again(job) {
    for (const worker of this.idle.splice(0)) worker.terminate();
    this.stop(job.id);
    if (job.tries > MOST_TRIES) {
      console.error(`roc-gui: worker task ${job.task}: the browser has no memory for it`);
      job.told.ended(OUT_OF_MEMORY, new Uint8Array());
      return;
    }
    // It keeps its place among those that run, and can be stopped there.
    const timer = setTimeout(() => {
      this.running.delete(job.id);
      this.waiting.unshift(job);
      this.next();
    }, 100);
    this.running.set(job.id, { worker: { terminate: () => clearTimeout(timer), postMessage() {} }, read: null });
  }

  open() {
    const worker = new Worker(new URL("./job.mjs", import.meta.url), { type: "module" });
    worker.postMessage(this.setup);
    return worker;
  }

  release(id, worker) {
    this.running.delete(id);
    if (this.idle.length < MOST_IDLE) this.idle.push(worker);
    else worker.terminate();
    this.next();
  }

  /** The page has read so many updates and bytes of a job. */
  took(id, updates, bytes) {
    const job = this.running.get(id);
    if (!job) return;
    if (job.read) {
      const read = new Int32Array(job.read);
      Atomics.add(read, 1, bytes);
      Atomics.add(read, 0, updates);
      Atomics.notify(read, 0);
      job.worker.postMessage({ took: [0, 0] });
    } else job.worker.postMessage({ took: [updates, bytes] });
  }

  /** End a job wherever it is. Its `told` hears nothing more. */
  stop(id) {
    this.waiting = this.waiting.filter((job) => job.id !== id);
    const job = this.running.get(id);
    if (!job) return;
    job.worker.terminate();
    this.running.delete(id);
    this.next();
  }

  close() {
    for (const { worker } of this.running.values()) worker.terminate();
    for (const worker of this.idle) worker.terminate();
    this.running.clear();
    this.idle = [];
    this.waiting = [];
  }
}
