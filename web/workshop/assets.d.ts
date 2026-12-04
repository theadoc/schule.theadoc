// esbuild loads SVG files as text (build.rs), to be inlined.
declare module "*.svg" {
  const markup: string;
  export default markup;
}
