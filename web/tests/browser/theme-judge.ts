// Whether Petal really has a theme, judged from what the page showed with it. A theme by itself, without a browser,
// so that the judging can be tried on made-up ones (tests/unit/theme-judge.test.ts). What is wrong comes back as
// sentences that name the theme; none means it is all there.

/** The values of the style variables of a page, by name. */
export type Variables = Record<string, string>;
export type ByLight = { day: Variables; lamplight: Variables };

/** A theme other than the usual one has colors of its own by day and by lamplight. Only what the usual theme changes
 *  with the light counts: a button's color is the same in both, so a theme that has only that has no colors. */
export function judgeColors(name: string, theme: ByLight, usual: ByLight): string[] {
  const lit = Object.keys(usual.day).filter((v) => usual.day[v] !== usual.lamplight[v]);
  return (["day", "lamplight"] as const)
    .filter((light) => lit.every((v) => theme[light][v] === usual[light][v]))
    .map((light) => `${name}: no colors by ${light}`);
}

export interface Fonts {
  serif: string;
  sans: string;
}
/** A font the typeface asks for first, how many files the page has for it and whether all of them loaded. */
export interface Font {
  family: string;
  files: number;
  loaded: boolean;
}

export function judgeTypeface(name: string, theme: Fonts, usual: Fonts, fonts: Font[]): string[] {
  if (theme.serif === usual.serif && theme.sans === usual.sans) return [`${name}: no fonts of its own`];
  return fonts.flatMap(({ family, files, loaded }) => {
    if (files === 0) return [`${name}: no font files for ${family}`];
    return loaded ? [] : [`${name}: the font ${family} does not load`];
  });
}

/** Text sizes of the words, in pixels. */
export function judgeSize(name: string, theme: string, usual: string): string[] {
  return theme === usual ? [`${name}: the words do not change size`] : [];
}
