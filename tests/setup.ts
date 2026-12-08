// Set the locale before test modules load. Keep the other navigator properties available.
const language = "en-GB";
const languages = Object.freeze([language]);

Object.defineProperties(navigator, {
  language: { configurable: true, get: () => language },
  languages: { configurable: true, get: () => languages },
});
