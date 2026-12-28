/** Whether a brief has one of the stand-in's words. Whole: "CHANGES-LIBRARY" does not say "HANG". */
export const says = (brief, word) => new RegExp(`(?<![A-Z-])${word}(?![A-Z-])`).test(brief);
