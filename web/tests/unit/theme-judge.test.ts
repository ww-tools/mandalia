import { expect, test } from "vitest";
import { judgeColors, judgeSize, judgeTypeface } from "../browser/theme-judge.ts";

const usual = {
  day: { "--ground": "white", "--line": "red", "--btn": "pink" },
  lamplight: { "--ground": "black", "--line": "rose", "--btn": "pink" },
};

test("a theme with nothing behind it is named", () => {
  // A name in lookChoices and no rule at all: the page stays as it was.
  expect(judgeColors("Made up", usual, usual)).toEqual(["Made up: no colors by day", "Made up: no colors by lamplight"]);
  // Its button and its day, but no lamplight: the button's color there is no color of the lamplight.
  const half = {
    day: { ...usual.day, "--ground": "ivory", "--btn": "green" },
    lamplight: { ...usual.lamplight, "--btn": "green" },
  };
  expect(judgeColors("Half", half, usual)).toEqual(["Half: no colors by lamplight"]);
  const whole = { day: half.day, lamplight: { ...half.lamplight, "--ground": "moss" } };
  expect(judgeColors("Whole", whole, usual)).toEqual([]);

  const fonts = { serif: '"Usual", serif', sans: '"Usual Sans", sans-serif' };
  const other = { serif: '"Other", serif', sans: '"Other Sans", sans-serif' };
  expect(judgeTypeface("Made up", fonts, fonts, [])).toEqual(["Made up: no fonts of its own"]);
  expect(
    judgeTypeface("Made up", other, fonts, [
      { family: "Other", files: 0, loaded: true },
      { family: "Other Sans", files: 2, loaded: false },
    ]),
  ).toEqual(["Made up: no font files for Other", "Made up: the font Other Sans does not load"]);
  expect(judgeTypeface("Whole", other, fonts, [{ family: "Other", files: 2, loaded: true }])).toEqual([]);

  expect(judgeSize("Made up", "16px", "16px")).toEqual(["Made up: the words do not change size"]);
  expect(judgeSize("Whole", "20px", "16px")).toEqual([]);
});
