const DEFAULT_WASM_URL = new URL("./sign_V1_bin.wasm", import.meta.url);

const heap = new Array(128).fill(undefined);
heap.push(undefined, null, true, false);
let heapNext = heap.length;

function getObject(idx) {
  return heap[idx];
}

function addHeapObject(obj) {
  if (heapNext === heap.length) heap.push(heap.length + 1);
  const idx = heapNext;
  heapNext = heap[idx];
  heap[idx] = obj;
  return idx;
}

function dropObject(idx) {
  const val = getObject(idx);
  if (idx < 132) return;
  heap[idx] = heapNext;
  heapNext = idx;
  return val;
}

function isLikeNone(value) {
  return value == null;
}

let cachedUint8Memory = null;
let cachedDataView = null;
let wasm = undefined;

function getUint8Memory() {
  if (cachedUint8Memory === null || cachedUint8Memory.byteLength === 0) {
    cachedUint8Memory = new Uint8Array(wasm.memory.buffer);
  }
  return cachedUint8Memory;
}

function getArrayU8FromWasm(ptr, len) {
  ptr >>>= 0;
  return getUint8Memory().subarray(ptr, ptr + len);
}

function getDataViewMemory() {
  if (
    cachedDataView === null ||
    cachedDataView.buffer.detached === true ||
    (cachedDataView.buffer.detached === undefined &&
      cachedDataView.buffer !== wasm.memory.buffer)
  ) {
    cachedDataView = new DataView(wasm.memory.buffer);
  }
  return cachedDataView;
}

const textEncoder =
  typeof TextEncoder !== "undefined"
    ? new TextEncoder("utf-8")
    : { encode: () => { throw new Error("TextEncoder not available"); } };

const encodeInto =
  typeof textEncoder.encodeInto === "function"
    ? (arg, view) => textEncoder.encodeInto(arg, view)
    : (arg, view) => {
        const bytes = textEncoder.encode(arg);
        view.set(bytes);
        return { read: arg.length, written: bytes.length };
      };

let WASM_VECTOR_LEN = 0;

function passStringToWasm(arg, malloc, realloc) {
  if (realloc === undefined) {
    const buf = textEncoder.encode(arg);
    const ptr = malloc(buf.length, 1) >>> 0;
    getUint8Memory().subarray(ptr, ptr + buf.length).set(buf);
    WASM_VECTOR_LEN = buf.length;
    return ptr;
  }

  let len = arg.length;
  let ptr = malloc(len, 1) >>> 0;
  const mem = getUint8Memory();
  let offset = 0;

  for (; offset < len; offset++) {
    const code = arg.charCodeAt(offset);
    if (code > 127) break;
    mem[ptr + offset] = code;
  }

  if (offset !== len) {
    if (offset !== 0) arg = arg.slice(offset);
    ptr = realloc(ptr, len, (len = offset + arg.length * 3), 1) >>> 0;
    const view = getUint8Memory().subarray(ptr + offset, ptr + len);
    const ret = encodeInto(arg, view);
    offset += ret.written;
    ptr = realloc(ptr, len, offset, 1) >>> 0;
  }

  WASM_VECTOR_LEN = offset;
  return ptr;
}

const textDecoder =
  typeof TextDecoder !== "undefined"
    ? new TextDecoder("utf-8", { ignoreBOM: true, fatal: true })
    : { decode: () => { throw new Error("TextDecoder not available"); } };

function getStringFromWasm(ptr, len) {
  ptr >>>= 0;
  return textDecoder.decode(getUint8Memory().subarray(ptr, ptr + len));
}

function handleError(f, args) {
  try {
    return f.apply(this, args);
  } catch (err) {
    wasm.__wbindgen_exn_store(addHeapObject(err));
  }
}

function getImports() {
  const imports = { wbg: {} };

  imports.wbg.__wbg_call_672a4d21634d4a24 = function () {
    return handleError(function (arg0, arg1) {
      return addHeapObject(getObject(arg0).call(getObject(arg1)));
    }, arguments);
  };

  imports.wbg.__wbg_getRandomValues_0fd9e2d73ca5f48f = function () {
    return handleError(function (arg0, arg1) {
      globalThis.crypto.getRandomValues(getArrayU8FromWasm(arg0, arg1));
    }, arguments);
  };

  imports.wbg.__wbg_getRandomValues_78e016fdd1d721cf = function () {
    return handleError(function (arg0, arg1) {
      globalThis.crypto.getRandomValues(getArrayU8FromWasm(arg0, arg1));
    }, arguments);
  };

  imports.wbg.__wbg_hostname_8d7204884eb7378b = function () {
    return handleError(function (retptr, arg0) {
      const ptr = passStringToWasm(
        getObject(arg0).hostname,
        wasm.__wbindgen_malloc,
        wasm.__wbindgen_realloc
      );
      const len = WASM_VECTOR_LEN;
      getDataViewMemory().setInt32(retptr + 4, len, true);
      getDataViewMemory().setInt32(retptr + 0, ptr, true);
    }, arguments);
  };

  imports.wbg.__wbg_instanceof_Window_def73ea0955fc569 = function (arg0) {
    try {
      return getObject(arg0) instanceof Window;
    } catch {
      return false;
    }
  };

  imports.wbg.__wbg_location_350d99456c2f3693 = function (arg0) {
    return addHeapObject(getObject(arg0).location);
  };

  imports.wbg.__wbg_log_3e09ed0f4b24f43a = function (arg0, arg1) {
    console.log(getStringFromWasm(arg0, arg1));
  };

  imports.wbg.__wbg_new_405e22f390576ce2 = function () {
    return addHeapObject({});
  };

  imports.wbg.__wbg_newnoargs_105ed471475aaf50 = function (arg0, arg1) {
    return addHeapObject(new Function(getStringFromWasm(arg0, arg1)));
  };

  imports.wbg.__wbg_now_807e54c39636c349 = function () {
    return Date.now();
  };

  imports.wbg.__wbg_set_3f1d0b984ed272ed = function (arg0, arg1, arg2) {
    getObject(arg0)[dropObject(arg1)] = dropObject(arg2);
  };

  imports.wbg.__wbg_static_accessor_GLOBAL_88a902d13a557d07 = function () {
    const val = typeof global === "undefined" ? null : global;
    return isLikeNone(val) ? 0 : addHeapObject(val);
  };

  imports.wbg.__wbg_static_accessor_GLOBAL_THIS_56578be7e9f832b0 = function () {
    const val = typeof globalThis === "undefined" ? null : globalThis;
    return isLikeNone(val) ? 0 : addHeapObject(val);
  };

  imports.wbg.__wbg_static_accessor_SELF_37c5d418e4bf5819 = function () {
    const val = typeof self === "undefined" ? null : self;
    return isLikeNone(val) ? 0 : addHeapObject(val);
  };

  imports.wbg.__wbg_static_accessor_WINDOW_5de37043a91a9c40 = function () {
    const val = typeof window === "undefined" ? null : window;
    return isLikeNone(val) ? 0 : addHeapObject(val);
  };

  imports.wbg.__wbindgen_copy_to_typed_array = function (arg0, arg1, arg2) {
    new Uint8Array(
      getObject(arg2).buffer,
      getObject(arg2).byteOffset,
      getObject(arg2).byteLength
    ).set(getArrayU8FromWasm(arg0, arg1));
  };

  imports.wbg.__wbindgen_debug_string = function (retptr, arg0) {
    const toDebugString = (val) => {
      const type = typeof val;
      if (type === "number" || type === "boolean" || val == null) {
        return `${val}`;
      }
      if (type === "string") {
        return `"${val}"`;
      }
      if (type === "symbol") {
        const desc = val.description;
        return desc == null ? "Symbol" : `Symbol(${desc})`;
      }
      if (type === "function") {
        const name = val.name;
        return typeof name === "string" && name.length > 0
          ? `Function(${name})`
          : "Function";
      }
      if (Array.isArray(val)) {
        let s = "[";
        if (val.length > 0) s += toDebugString(val[0]);
        for (let i = 1; i < val.length; i++) {
          s += ", " + toDebugString(val[i]);
        }
        s += "]";
        return s;
      }
      const m = /\[object ([^\]]+)\]/.exec(Object.prototype.toString.call(val));
      if (!m || m.length <= 1) {
        return Object.prototype.toString.call(val);
      }
      const className = m[1];
      if (className === "Object") {
        try {
          return "Object(" + JSON.stringify(val) + ")";
        } catch {
          return "Object";
        }
      }
      if (val instanceof Error) {
        return `${val.name}: ${val.message}\n${val.stack}`;
      }
      return className;
    };

    const ptr = passStringToWasm(
      toDebugString(getObject(arg0)),
      wasm.__wbindgen_malloc,
      wasm.__wbindgen_realloc
    );
    const len = WASM_VECTOR_LEN;
    getDataViewMemory().setInt32(retptr + 4, len, true);
    getDataViewMemory().setInt32(retptr + 0, ptr, true);
  };

  imports.wbg.__wbindgen_error_new = function (arg0, arg1) {
    return addHeapObject(new Error(getStringFromWasm(arg0, arg1)));
  };

  imports.wbg.__wbindgen_is_undefined = function (arg0) {
    return getObject(arg0) === undefined;
  };

  imports.wbg.__wbindgen_object_clone_ref = function (arg0) {
    return addHeapObject(getObject(arg0));
  };

  imports.wbg.__wbindgen_object_drop_ref = function (arg0) {
    dropObject(arg0);
  };

  imports.wbg.__wbindgen_string_new = function (arg0, arg1) {
    return addHeapObject(getStringFromWasm(arg0, arg1));
  };

  imports.wbg.__wbindgen_throw = function (arg0, arg1) {
    throw new Error(getStringFromWasm(arg0, arg1));
  };

  return imports;
}

function finalizeInit(instance, module) {
  wasm = instance.exports;
  init.__wbindgen_wasm_module = module;
  cachedDataView = null;
  cachedUint8Memory = null;
  return wasm;
}

async function loadWasm(input, imports) {
  if (typeof Response === "function" && input instanceof Response) {
    if (typeof WebAssembly.instantiateStreaming === "function") {
      try {
        return await WebAssembly.instantiateStreaming(input, imports);
      } catch (err) {
        if (input.headers.get("Content-Type") === "application/wasm") {
          throw err;
        }
        console.warn(
          "`WebAssembly.instantiateStreaming` failed because your server does not serve Wasm with `application/wasm` MIME type. Falling back to `WebAssembly.instantiate` which is slower. Original error:\n",
          err
        );
      }
    }
    const bytes = await input.arrayBuffer();
    return WebAssembly.instantiate(bytes, imports);
  }

  const result = await WebAssembly.instantiate(input, imports);
  if (result instanceof WebAssembly.Instance) {
    return { instance: result, module: input };
  }
  return result;
}

/**
 * @param {RequestInfo | URL | Response | BufferSource | WebAssembly.Module | { module_or_path?: unknown } | undefined} moduleOrPath
 */
export default async function init(moduleOrPath) {
  if (wasm !== undefined) return wasm;

  if (moduleOrPath !== undefined) {
    if (Object.getPrototypeOf(moduleOrPath) === Object.prototype) {
      moduleOrPath = moduleOrPath.module_or_path;
    } else {
      console.warn(
        "using deprecated parameters for the initialization function; pass a single object instead"
      );
    }
  }

  if (moduleOrPath === undefined) {
    moduleOrPath = DEFAULT_WASM_URL;
  }

  const imports = getImports();
  let source = moduleOrPath;

  if (
    typeof source === "string" ||
    (typeof Request === "function" && source instanceof Request) ||
    (typeof URL === "function" && source instanceof URL)
  ) {
    source = fetch(source);
  }

  const { instance, module } = await loadWasm(await source, imports);
  return finalizeInit(instance, module);
}

/**
 * @param {BufferSource | WebAssembly.Module | { module?: unknown } | undefined} module
 */
export function initSync(module) {
  if (wasm !== undefined) return wasm;

  if (module !== undefined) {
    if (Object.getPrototypeOf(module) === Object.prototype) {
      module = module.module;
    } else {
      console.warn(
        "using deprecated parameters for `initSync()`; pass a single object instead"
      );
    }
  }

  const imports = getImports();
  if (!(module instanceof WebAssembly.Module)) {
    module = new WebAssembly.Module(module);
  }
  const instance = new WebAssembly.Instance(module, imports);
  return finalizeInit(instance, module);
}

if (typeof TextDecoder !== "undefined") {
  textDecoder.decode();
}

/**
 * @param {string | null | undefined} input
 * @returns {string}
 */
export function sign_v1(input) {
  try {
    const retptr = wasm.__wbindgen_add_to_stack_pointer(-16);
    const ptr = isLikeNone(input)
      ? 0
      : passStringToWasm(input, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len = WASM_VECTOR_LEN;
    wasm.sign_v1(retptr, ptr, len);
    const r0 = getDataViewMemory().getInt32(retptr + 0, true);
    const r1 = getDataViewMemory().getInt32(retptr + 4, true);
    if (getDataViewMemory().getInt32(retptr + 8, true)) {
      throw dropObject(r1);
    }
    return dropObject(r0);
  } finally {
    wasm.__wbindgen_add_to_stack_pointer(16);
  }
}

/**
 * @param {Uint8Array} input
 */
export function decrypt_v1(input) {
  const ptr = wasm.__wbindgen_malloc(input.length, 1) >>> 0;
  getUint8Memory().set(input, ptr);
  WASM_VECTOR_LEN = input.length;
  wasm.decrypt_v1(ptr, WASM_VECTOR_LEN, addHeapObject(input));
}
