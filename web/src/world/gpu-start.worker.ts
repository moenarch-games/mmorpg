/** Makes a throwaway WebGL context and reads from it, which returns once the GPU process answers (`startGpu`, #1919). */
const gl = new OffscreenCanvas(1, 1).getContext("webgl2");
gl?.getParameter(gl.VERSION);
self.postMessage(null);

export {};
