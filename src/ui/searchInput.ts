// Attributes of every search field (#619): repo names, labels and issue titles are not words, so
// no autocorrect bubble, capitalisation or spelling marks over what the user types.
export const searchInputProps = {
  autoComplete: "off",
  autoCorrect: "off",
  autoCapitalize: "off",
  spellCheck: false,
} as const;
