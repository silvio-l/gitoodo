// What site/docs/build.ts loads through Vite's module runner: the generator, the version badge
// logic, the link check and the theme rewrite of docs.css.

export { renderDocs } from "./pages";
export { docsVersion } from "./version";
export { checkLinks, formatProblems } from "./links";
export { themeCss } from "../themeHead";
