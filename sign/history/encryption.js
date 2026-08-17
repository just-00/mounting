let wasm_bindgen;
!function() {
    console.log("运行")
    var n = {};
    let t, a = ("undefined" != typeof document && null !== document.currentScript && (t = new URL(document.currentScript.src,location.href).toString()),
    void 0);
    const r = new Array(128).fill(void 0);
    function o(n) {
        return r[n]
    }
    r.push(void 0, null, !0, !1);
    let i = r.length;
    function c(n) {
        i === r.length && r.push(r.length + 1);
        var e = i;
        return i = r[e],
        r[e] = n,
        e
    }
    function e(n, e) {
        try {
            return n.apply(this, e)
        } catch (n) {
            a.__wbindgen_exn_store(c(n))
        }
    }
    let u = null;
    function f() {
        return u = null !== u && 0 !== u.byteLength ? u : new Uint8Array(a.memory.buffer)
    }
    function _(n, e) {
        return n >>>= 0,
        f().subarray(+n, +n + e)
    }
    let l = 0;
    const s = "undefined" != typeof TextEncoder ? new TextEncoder("utf-8") : {
        encode: () => {
            throw Error("TextEncoder not available")
        }
    }
      , b = "function" == typeof s.encodeInto ? function(n, e) {
        return s.encodeInto(n, e)
    }
    : function(n, e) {
        var t = s.encode(n);
        return e.set(t),
        {
            read: n.length,
            written: t.length
        }
    }
    ;
    function d(n, e, t) {
        if (void 0 === t) {
            var r = s.encode(n);
            const i = e(r.length, 1) >>> 0;
            return f().subarray(i, i + r.length).set(r),
            l = r.length,
            i
        }
        let o = n.length
          , i = e(o, 1) >>> 0;
        var a = f();
        let c = 0;
        for (; c < o; c++) {
            var u = n.charCodeAt(c);
            if (127 < u)
                break;
            a[i + c] = u
        }
        return c !== o && (0 !== c && (n = n.slice(c)),
        i = t(i, o, o = c + 3 * n.length, 1) >>> 0,
        r = f().subarray(i + c, i + o),
        e = b(n, r),
        c += e.written,
        i = t(i, o, c, 1) >>> 0),
        l = c,
        i
    }
    let g = null;
    function w() {
        return g = null === g || !0 === g.buffer.detached || void 0 === g.buffer.detached && g.buffer !== a.memory.buffer ? new DataView(a.memory.buffer) : g
    }
    const y = "undefined" != typeof TextDecoder ? new TextDecoder("utf-8",{
        ignoreBOM: !0,
        fatal: !0
    }) : {
        decode: () => {
            throw Error("TextDecoder not available")
        }
    };
    function p(n, e) {
        return n >>>= 0,
        y.decode(f().subarray(n, n + e))
    }
    function m(n) {
        var e = o(n);
        return (n = n) < 132 || (r[n] = i,
        i = n),
        e
    }
    function h(n) {
        return null == n
    }
    function v() {
        var n = {
            wbg: {}
        };
        return n.wbg.__wbg_call_672a4d21634d4a24 = function() {
            return e(function(n, e) {
                return c(o(n).call(o(e)))
            }, arguments)
        }
        ,
        n.wbg.__wbg_getRandomValues_0fd9e2d73ca5f48f = function() {
            return e(function(n, e) {
                globalThis.crypto.getRandomValues(_(n, e))
            }, arguments)
        }
        ,
        n.wbg.__wbg_getRandomValues_78e016fdd1d721cf = function() {
            return e(function(n, e) {
                globalThis.crypto.getRandomValues(_(n, e))
            }, arguments)
        }
        ,
        n.wbg.__wbg_hostname_8d7204884eb7378b = function() {
            return e(function(n, e) {
                var e = d(o(e).hostname, a.__wbindgen_malloc, a.__wbindgen_realloc)
                  , t = l;
                w().setInt32(n + 4, t, !0),
                w().setInt32(n + 0, e, !0)
            }, arguments)
        }
        ,
        n.wbg.__wbg_instanceof_Window_def73ea0955fc569 = function(n) {
            let e;
            try {
                e = o(n)instanceof Window
            } catch (n) {
                e = !1
            }
            return e
        }
        ,
        n.wbg.__wbg_location_350d99456c2f3693 = function(n) {
            return c(o(n).location)
        }
        ,
        n.wbg.__wbg_log_3e09ed0f4b24f43a = function(n, e) {
            console.log(p(n, e))
        }
        ,
        n.wbg.__wbg_new_405e22f390576ce2 = function() {
            return c(new Object)
        }
        ,
        n.wbg.__wbg_newnoargs_105ed471475aaf50 = function(n, e) {
            return c(new Function(p(n, e)))
        }
        ,
        n.wbg.__wbg_now_807e54c39636c349 = function() {
            return Date.now()
        }
        ,
        n.wbg.__wbg_set_3f1d0b984ed272ed = function(n, e, t) {
            o(n)[m(e)] = m(t)
        }
        ,
        n.wbg.__wbg_static_accessor_GLOBAL_88a902d13a557d07 = function() {
            var n = "undefined" == typeof global ? null : global;
            return h(n) ? 0 : c(n)
        }
        ,
        n.wbg.__wbg_static_accessor_GLOBAL_THIS_56578be7e9f832b0 = function() {
            var n = "undefined" == typeof globalThis ? null : globalThis;
            return h(n) ? 0 : c(n)
        }
        ,
        n.wbg.__wbg_static_accessor_SELF_37c5d418e4bf5819 = function() {
            var n = "undefined" == typeof self ? null : self;
            return h(n) ? 0 : c(n)
        }
        ,
        n.wbg.__wbg_static_accessor_WINDOW_5de37043a91a9c40 = function() {
            var n = "undefined" == typeof window ? null : window;
            return h(n) ? 0 : c(n)
        }
        ,
        n.wbg.__wbindgen_copy_to_typed_array = function(n, e, t) {
            new Uint8Array(o(t).buffer,o(t).byteOffset,o(t).byteLength).set(_(n, e))
        }
        ,
        n.wbg.__wbindgen_debug_string = function(n, e) {
            var e = d(function t(r) {
                var n, e = typeof r;
                if ("number" == e || "boolean" == e || null == r)
                    return "" + r;
                if ("string" == e)
                    return `"${r}"`;
                if ("symbol" == e)
                    return null == (n = r.description) ? "Symbol" : `Symbol(${n})`;
                if ("function" == e)
                    return "string" == typeof (n = r.name) && 0 < n.length ? `Function(${n})` : "Function";
                if (Array.isArray(r)) {
                    var o = r.length;
                    let e = "[";
                    0 < o && (e += t(r[0]));
                    for (let n = 1; n < o; n++)
                        e += ", " + t(r[n]);
                    return e += "]"
                }
                e = /\[object ([^\]]+)\]/.exec(toString.call(r));
                let i;
                if (!(e && 1 < e.length))
                    return toString.call(r);
                if ("Object" == (i = e[1]))
                    try {
                        return "Object(" + JSON.stringify(r) + ")"
                    } catch (n) {
                        return "Object"
                    }
                return r instanceof Error ? r.name + `: ${r.message}
` + r.stack : i
            }(o(e)), a.__wbindgen_malloc, a.__wbindgen_realloc)
              , t = l;
            w().setInt32(n + 4, t, !0),
            w().setInt32(n + 0, e, !0)
        }
        ,
        n.wbg.__wbindgen_error_new = function(n, e) {
            return c(new Error(p(n, e)))
        }
        ,
        n.wbg.__wbindgen_is_undefined = function(n) {
            return void 0 === o(n)
        }
        ,
        n.wbg.__wbindgen_object_clone_ref = function(n) {
            return c(o(n))
        }
        ,
        n.wbg.__wbindgen_object_drop_ref = function(n) {
            m(n)
        }
        ,
        n.wbg.__wbindgen_string_new = function(n, e) {
            return c(p(n, e))
        }
        ,
        n.wbg.__wbindgen_throw = function(n, e) {
            throw new Error(p(n, e))
        }
        ,
        n
    }
    function A(n, e) {
        return a = n.exports,
        O.__wbindgen_wasm_module = e,
        g = null,
        u = null,
        a
    }
    async function O(n) {
        if (void 0 !== a)
            return a;
        void 0 !== n && (Object.getPrototypeOf(n) === Object.prototype ? n = n.module_or_path : console.warn("using deprecated parameters for the initialization function; pass a single object instead")),
        void 0 === n && void 0 !== t && (n = t.replace(/\.js$/, "_bg.wasm"));
        var e = v()
          , {instance: n, module: e} = await async function(e, n) {
            if ("function" == typeof Response && e instanceof Response) {
                if ("function" == typeof WebAssembly.instantiateStreaming)
                    try {
                        return await WebAssembly.instantiateStreaming(e, n)
                    } catch (n) {
                        if ("application/wasm" == e.headers.get("Content-Type"))
                            throw n;
                        console.warn("`WebAssembly.instantiateStreaming` failed because your server does not serve Wasm with `application/wasm` MIME type. Falling back to `WebAssembly.instantiate` which is slower. Original error:\n", n)
                    }
                var t = await e.arrayBuffer();
                return WebAssembly.instantiate(t, n)
            }
            return (t = await WebAssembly.instantiate(e, n))instanceof WebAssembly.Instance ? {
                instance: t,
                module: e
            } : t
        }(await (n = "string" == typeof n || "function" == typeof Request && n instanceof Request || "function" == typeof URL && n instanceof URL ? fetch(n) : n), e);
        return A(n, e)
    }
    "undefined" != typeof TextDecoder && y.decode(),
    n.sign_v1 = function(n) {
        try {
            var e = a.__wbindgen_add_to_stack_pointer(-16)
              , t = h(n) ? 0 : d(n, a.__wbindgen_malloc, a.__wbindgen_realloc)
              , r = l
              , o = (a.sign_v1(e, t, r),
            w().getInt32(e + 0, !0))
              , i = w().getInt32(e + 4, !0);
            if (w().getInt32(e + 8, !0))
                throw m(i);
            return m(o)
        } finally {
            a.__wbindgen_add_to_stack_pointer(16)
        }
    }
    ,
    n.decrypt_v1 = function(n) {
        e = n,
        t = (t = a.__wbindgen_malloc)(+e.length, 1) >>> 0,
        f().set(e, t),
        l = e.length;
        var e = t
          , t = l;
        a.decrypt_v1(e, t, c(n))
    }
    ,
    wasm_bindgen = Object.assign(O, {
        initSync: function(n) {
            if (void 0 !== a)
                return a;
            void 0 !== n && (Object.getPrototypeOf(n) === Object.prototype ? n = n.module : console.warn("using deprecated parameters for `initSync()`; pass a single object instead"));
            var e = v();
            return n instanceof WebAssembly.Module || (n = new WebAssembly.Module(n)),
            A(e = new WebAssembly.Instance(n,e), n)
        }
    }, n)
}();
