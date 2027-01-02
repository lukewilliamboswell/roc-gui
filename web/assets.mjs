/** Where a file is that the application ships, by its path in `assets/`. */
export const assetUrl = (path) => new URL(`assets/${path.split("/").map(encodeURIComponent).join("/")}`, import.meta.url);
