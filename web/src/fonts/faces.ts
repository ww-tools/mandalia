// The faces bundled with the application. Nothing is fetched at run time (spec 10 section 3.7).
// Only weights that exist are imported: regular and bold, and the regular italic where the face has one.
export interface Face {
  family: string;
  /** The npm package that carries the files and the licence text. */
  pkg: string;
  weights: readonly (400 | 700)[];
  italic: boolean;
  /** Where it is used. */
  use: 'heading' | 'text' | 'mono';
}

export const FACES: readonly Face[] = [
  { family: 'Averia Serif Libre', pkg: '@fontsource/averia-serif-libre', weights: [400, 700], italic: true, use: 'heading' },
  { family: 'Averia Sans Libre', pkg: '@fontsource/averia-sans-libre', weights: [400, 700], italic: true, use: 'text' },
  { family: 'Courier Prime', pkg: '@fontsource/courier-prime', weights: [400, 700], italic: false, use: 'mono' },
  { family: 'Alegreya', pkg: '@fontsource/alegreya', weights: [400, 700], italic: true, use: 'heading' },
  { family: 'Alegreya Sans', pkg: '@fontsource/alegreya-sans', weights: [400, 700], italic: true, use: 'text' },
  { family: 'Literata', pkg: '@fontsource/literata', weights: [400, 700], italic: true, use: 'heading' },
  { family: 'Atkinson Hyperlegible', pkg: '@fontsource/atkinson-hyperlegible', weights: [400, 700], italic: true, use: 'text' },
  { family: 'Fredoka', pkg: '@fontsource/fredoka', weights: [400, 700], italic: false, use: 'heading' },
  { family: 'Nunito', pkg: '@fontsource/nunito', weights: [400, 700], italic: false, use: 'text' },
];
