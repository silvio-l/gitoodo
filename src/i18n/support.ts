import { defineMessages } from "./define";

/** Voluntary support: settings entry, support page and the inline ask. Never "Spende". */
export const support = defineMessages({
  de: {
    entry: "Entwicklung unterstützen",
    entryHint: "Freiwillig, schaltet nichts frei",

    title: "Entwicklung unterstützen",
    intro:
      "Gitoodo ist Open Source und bleibt vollständig nutzbar. Wenn es dir Arbeit abnimmt, kannst du die Weiterentwicklung freiwillig unterstützen. Das schaltet nichts frei.",
    introFree:
      "Gitoodo ist Open Source. Wenn es dir Arbeit abnimmt, hilft ein Stern oder eine Empfehlung, damit mehr Menschen es finden.",
    amountHint: "Den Betrag wählst du beim Anbieter. Monatlich nur, wenn du es dort auswählst.",

    paypal: "PayPal",
    paypalRhythm: "Einmalig, beliebiger Betrag, ohne Konto",
    paypalLabel: "Mit PayPal unterstützen (einmalig, beliebiger Betrag, ohne Konto)",
    kofi: "Ko-fi",
    kofiRhythm: "Einmalig oder monatlich, ohne Konto",
    kofiLabel: "Mit Ko-fi unterstützen (einmalig oder monatlich, ohne Konto)",
    github: "GitHub Sponsors",
    githubRhythm: "Monatlich oder einmalig, mit GitHub-Konto",
    githubLabel: "Mit GitHub Sponsors unterstützen (monatlich oder einmalig)",
    bmac: "Buy Me a Coffee",
    bmacRhythm: "Einmalig, mit Karte, Apple Pay oder Google Pay",
    bmacLabel: "Mit Buy Me a Coffee unterstützen (einmalig)",
    more: "Weitere Wege",
    opensBrowser: "Öffnet im Browser",

    freeTitle: "Ohne Geld",
    star: "Stern geben",
    starLabel: "Gitoodo auf GitHub einen Stern geben",
    share: "Link teilen",
    loading: "Wege zum Unterstützen werden geladen …",
    copied: "Link kopiert.",
    openFailed: "Der Link ließ sich nicht öffnen.",
    copyFailed: "Der Link ließ sich nicht kopieren.",
    missing: "In diesem Build fehlt die Adresse für: {ways}.",
    missingProject: "Projektseite",

    askTitle: "Gefällt dir Gitoodo?",
    askText: "Du kannst die Entwicklung freiwillig unterstützen. Es bleibt alles nutzbar.",
    askTextFree: "Ein Stern oder eine Empfehlung hilft, damit mehr Menschen Gitoodo finden.",
    askOpen: "Unterstützen",
    askLater: "Später",
    askNever: "Nicht mehr fragen",
  },
  en: {
    entry: "Support development",
    entryHint: "Voluntary, unlocks nothing",

    title: "Support development",
    intro:
      "Gitoodo is open source and stays fully usable. If it saves you work, you can support its development voluntarily. It unlocks nothing.",
    introFree:
      "Gitoodo is open source. If it saves you work, a star or a recommendation helps more people find it.",
    amountHint: "You choose the amount at the provider. Monthly only if you pick it there.",

    paypal: "PayPal",
    paypalRhythm: "One-time, any amount, no account",
    paypalLabel: "Support with PayPal (one-time, any amount, no account)",
    kofi: "Ko-fi",
    kofiRhythm: "One-time or monthly, no account",
    kofiLabel: "Support with Ko-fi (one-time or monthly, no account)",
    github: "GitHub Sponsors",
    githubRhythm: "Monthly or one-time, with a GitHub account",
    githubLabel: "Support with GitHub Sponsors (monthly or one-time)",
    bmac: "Buy Me a Coffee",
    bmacRhythm: "One-time, with card, Apple Pay or Google Pay",
    bmacLabel: "Support with Buy Me a Coffee (one-time)",
    more: "More ways",
    opensBrowser: "Opens in the browser",

    freeTitle: "Without money",
    star: "Give a star",
    starLabel: "Give a star to Gitoodo on GitHub",
    share: "Share link",
    loading: "Loading the ways to support …",
    copied: "Link copied.",
    openFailed: "The link could not be opened.",
    copyFailed: "The link could not be copied.",
    missing: "This build has no address for: {ways}.",
    missingProject: "project page",

    askTitle: "Enjoying Gitoodo?",
    askText: "You can support its development voluntarily. Everything stays usable.",
    askTextFree: "A star or a recommendation helps more people find Gitoodo.",
    askOpen: "Support",
    askLater: "Later",
    askNever: "Don't ask again",
  },
});
