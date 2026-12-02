// three.js's Basis Universal transcoder for KTX2 textures (KHR_texture_basisu, #1471), served
// by the studio itself beside the page at `basis/`.
//
// three ships the transcoder as an Emscripten embind build, and embind compiles each bound
// function's JS invoker with `new Function`: it needs `'unsafe-eval'`, which the studio's
// Content-Security-Policy does not grant. The two invoker factories are replaced with closures
// that do the same work, as Emscripten itself does when built with `-sDYNAMIC_EXECUTION=0`, so
// the transcoder runs under `script-src 'self' 'wasm-unsafe-eval'`. A three.js update that
// changes either factory fails the build here instead of shipping a transcoder that needs eval.

import { readFileSync } from "node:fs";
import { createRequire } from "node:module";
import { dirname, join } from "node:path";

/** The served files, by their path below the page. */
export const TRANSCODER_FILES = ["basis/basis_transcoder.js", "basis/basis_transcoder.wasm"] as const;

const PATCHES: { what: string; from: string; to: string }[] = [
  {
    // craftInvokerFunction: the invoker of every bound function, constructor and method.
    what: "embind invoker",
    from: "let[args,invokerFnBody]=createJsInvoker(argTypes,isClassMethodFunc,returns,isAsync);args.push(invokerFnBody);var invokerFn=newFunc(Function,args)(...closureArgs);",
    to: "var invokerFn=function(...callArgs){if(callArgs.length!==argCount-2){throwBindingError(`function ${humanName} called with ${callArgs.length} arguments, expected ${argCount-2}`)}"
      + "var destructors=needsDestructorStack?[]:null;var thisWired;var argsWired=[];var wired=[cppTargetFunc];"
      + "if(isClassMethodFunc){thisWired=argTypes[1].toWireType(destructors,this);wired.push(thisWired)}"
      + "for(var i=0;i<argCount-2;++i){argsWired.push(argTypes[i+2].toWireType(destructors,callArgs[i]));wired.push(argsWired[i])}"
      + "var rv=cppInvokerFunc(...wired);"
      + "if(needsDestructorStack){runDestructors(destructors)}else{for(var i=isClassMethodFunc?1:2;i<argTypes.length;++i){if(argTypes[i].destructorFunction!==null){argTypes[i].destructorFunction(i===1?thisWired:argsWired[i-2])}}}"
      + "if(returns){return argTypes[0].fromWireType(rv)}};",
  },
  {
    // __emval_get_method_caller: C++ calling a JS function or method through `emscripten::val`.
    what: "emval method caller",
    from: "params.push(functionBody);var invokerFunction=newFunc(Function,params)(...args);",
    to: "var invokerFunction=function(obj,func,destructorsRef,argsPointer){var values=kind===0?[obj]:[];var offset=0;"
      + "for(var i=0;i<argCount;++i){values.push(types[i].readValueFromPointer(argsPointer+offset));offset+=types[i].argPackAdvance}"
      + "var rv=kind===1?reflectConstruct(func,values):func.call(...values);"
      + "if(!retType.isVoid){return emval_returnValue(retType,destructorsRef,rv)}};",
  },
];

/** Applies the no-eval patches to three's transcoder; throws when three's source has moved on. */
export function withoutEval(source: string): string {
  let out = source;
  for (const patch of PATCHES) {
    const at = out.indexOf(patch.from);
    if (at < 0 || out.indexOf(patch.from, at + 1) >= 0) {
      throw new Error(`basis_transcoder.js: the ${patch.what} is not where #1471 expects it; update scripts/basis-transcoder.ts for this three.js`);
    }
    out = out.slice(0, at) + patch.to + out.slice(at + patch.from.length);
  }
  if (/newFunc\(Function/.test(out)) { throw new Error("basis_transcoder.js still builds functions from strings"); }
  return out;
}

/** The transcoder's served files: the patched JS wrapper and three's WASM binary unchanged. */
export function transcoderFiles(): Record<(typeof TRANSCODER_FILES)[number], string | Uint8Array<ArrayBuffer>> {
  const require = createRequire(import.meta.url);
  const dir = dirname(require.resolve("three/examples/jsm/libs/basis/basis_transcoder.js"));
  return {
    "basis/basis_transcoder.js": withoutEval(readFileSync(join(dir, "basis_transcoder.js"), "utf8")),
    "basis/basis_transcoder.wasm": new Uint8Array(readFileSync(join(dir, "basis_transcoder.wasm"))),
  };
}
