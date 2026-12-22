// "Make it yours" (spec 10 section 3.7, drawing W-Personal). Nothing here changes the computer: each choice is worn
// by this page at once, and kept with the rest when the instance makes its data folder.
import { Greeting } from '../../../app/Greeting.tsx';
import type { Personal } from '../../../api/types.ts';
import { DashedSign } from '../../../signs/index.tsx';
import { COLOUR_SETS, builtinPack, packId } from '../../../theme/packs.ts';
import type { ColourSet } from '../../../theme/packs.ts';
import { DEFAULT_LOOK } from '../../../theme/apply.ts';
import { usePreferences } from '../../../theme/preferences.tsx';
import { Button, Field } from '../../../ui/index.ts';
import { useWords } from '../../../words/index.ts';
import type { WordKey } from '../../../words/index.ts';
import type { Controller } from '../controller.ts';
import { PageLayout } from '../PageLayout.tsx';

type Look = Personal['look'];

const LIGHTS: readonly Look['light'][] = ['system', 'day', 'lamplight'];
const SIZES: readonly Look['text_size'][] = ['small', 'regular', 'large', 'largest'];
const TYPES: readonly Look['typefaces'][] = ['averia', 'alegreya', 'clear', 'round', 'system'];

const LIGHT_WORD: Record<Look['light'], WordKey> = { system: 'look.light.system', day: 'look.light.day', lamplight: 'look.light.lamplight' };
const SIZE_WORD: Record<Look['text_size'], WordKey> = { small: 'look.size.small', regular: 'look.size.regular', large: 'look.size.large', largest: 'look.size.largest' };
const COLOUR_WORD: Record<ColourSet, WordKey> = {
  'pink-and-cream': 'look.colours.pink-and-cream',
  'gold-and-rose': 'look.colours.gold-and-rose',
  'strawberries-and-cream': 'look.colours.strawberries-and-cream',
  'sage-and-cream': 'look.colours.sage-and-cream',
  'plum-and-blush': 'look.colours.plum-and-blush',
  'linen-and-ink': 'look.colours.linen-and-ink',
};
const TYPE_WORD: Record<Look['typefaces'], { name: WordKey; faces: WordKey }> = {
  averia: { name: 'look.type.averia.name', faces: 'look.type.averia.faces' },
  alegreya: { name: 'look.type.alegreya.name', faces: 'look.type.alegreya.faces' },
  clear: { name: 'look.type.clear.name', faces: 'look.type.clear.faces' },
  round: { name: 'look.type.round.name', faces: 'look.type.round.faces' },
  system: { name: 'look.type.system.name', faces: 'look.type.system.faces' },
};

/** The four colours drawn on an option: main button, needs-you box, Activity page, line. Read from the packs. */
function swatches(set: ColourSet): string[] {
  const result = builtinPack(packId(set, 'day'));
  if (result === undefined || !result.ok) return [];
  const { pack } = result;
  return [pack.color.accent, pack.extra['need'] ?? pack.color.surface_panel, pack.color.surface_panel, pack.color.focus];
}

function OptionButton({ pressed, onPick, children, wide = false }: { pressed: boolean; onPick: () => void; children: React.ReactNode; wide?: boolean }): React.JSX.Element {
  return (
    <button type="button" className={`setup-option${wide ? ' setup-option--wide' : ''}`} aria-pressed={pressed} onClick={onPick}>
      {children}
    </button>
  );
}

export function Preview({ look }: { look: Look }): React.JSX.Element {
  const { t } = useWords();
  const small = look.text_size === 'large' || look.text_size === 'largest';
  return (
    <aside className="setup-notes" aria-labelledby="setup-preview-title">
      <h2 id="setup-preview-title">{t('look.preview.title')}</h2>
      <div className="setup-preview">
        <Greeting />
        <div className="setup-preview__need">
          <h3>{t('look.preview.need_title')}</h3>
          <p>
            <strong>{t('look.preview.need_item')}</strong> {t('look.preview.need_line')} <span className="setup-preview__wait">{t('look.preview.need_wait')}</span>
          </p>
          <div className="setup-preview__buttons" inert>
            <Button variant="main" tabIndex={-1}>
              {t('look.preview.approve')}
            </Button>
            <Button variant="second" onNeed tabIndex={-1}>
              {t('look.preview.show')}
            </Button>
          </div>
        </div>
        <p className="setup-preview__line">
          <span className="setup-preview__time">{t('look.preview.activity_time')}</span> <em>{t('look.preview.activity_actor')}</em> {t('look.preview.activity_line')}{' '}
          <strong className="setup-preview__stuck">{t('look.preview.stuck')}</strong> {t('look.preview.stuck_on')}
        </p>
      </div>
      {!small && (
        <div className="setup-later">
          <h3>{t('look.later.title')}</h3>
          <ul className="setup-notes__list">
            {(['look.later.rows', 'look.later.notice', 'look.later.formats'] as const).map((key) => (
              <li key={key}>
                <DashedSign />
                <span>{t(key)}</span>
              </li>
            ))}
          </ul>
        </div>
      )}
    </aside>
  );
}

export function LookPage({ ctl }: { ctl: Controller }): React.JSX.Element {
  const { t, tk } = useWords();
  const { personal, update } = usePreferences();
  const look = personal.look;
  const set = (patch: Partial<Look>): void => {
    void update({ look: patch }, { persist: false });
  };
  const keep = (): void => {
    void update({ look: DEFAULT_LOOK, you: { name: ctl.view.account_name ?? '' } }, { persist: false });
    ctl.next();
  };
  return (
    <PageLayout
      ctl={ctl}
      title={t('look.title')}
      lead={t('look.intro')}
      footer={{ main: { label: t('setup.next_folders'), onClick: ctl.next }, second: { label: t('setup.keep_suggestions'), onClick: keep } }}
      aside={<Preview look={look} />}
    >
      <div className="setup-look__name">
        <Field
          label={
            <>
              {t('look.name.label')} <span className="setup-soft">{t('look.name.help')}</span>
            </>
          }
          help={t('look.name.privacy')}
          placeholder={t('look.name.placeholder')}
          maxLength={40}
          autoComplete="off"
          value={personal.you.name}
          onChange={(e) => {
            void update({ you: { name: e.target.value } }, { persist: false });
          }}
        />
      </div>
      <div role="group" aria-labelledby="setup-look-colours" className="setup-look__group">
        <h2 id="setup-look-colours">{t('look.colours.label')}</h2>
        <div className="setup-options setup-options--3">
          {COLOUR_SETS.map((set_) => (
            <OptionButton
              key={set_}
              pressed={look.colours === set_}
              onPick={() => {
                set({ colours: set_ });
              }}
            >
              <span className="setup-swatches" aria-hidden="true">
                {swatches(set_).map((colour, i) => (
                  <span key={i} className="setup-swatch" style={{ background: colour }} />
                ))}
              </span>
              {tk(COLOUR_WORD[set_])}
            </OptionButton>
          ))}
        </div>
      </div>
      <div className="setup-look__two">
        <div role="group" aria-labelledby="setup-look-light" className="setup-look__group">
          <h2 id="setup-look-light">{t('look.light.label')}</h2>
          <div className="setup-options setup-options--3">
            {LIGHTS.map((light) => (
              <OptionButton
                key={light}
                pressed={look.light === light}
                onPick={() => {
                  set({ light });
                }}
              >
                {tk(LIGHT_WORD[light])}
              </OptionButton>
            ))}
          </div>
        </div>
        <div role="group" aria-labelledby="setup-look-size" className="setup-look__group">
          <h2 id="setup-look-size">{t('look.size.label')}</h2>
          <div className="setup-options setup-options--4">
            {SIZES.map((size) => (
              <OptionButton
                key={size}
                pressed={look.text_size === size}
                onPick={() => {
                  set({ text_size: size });
                }}
              >
                {tk(SIZE_WORD[size])}
              </OptionButton>
            ))}
          </div>
        </div>
      </div>
      <div role="group" aria-labelledby="setup-look-type" className="setup-look__group">
        <h2 id="setup-look-type">{t('look.type.label')}</h2>
        <div className="setup-options setup-options--5">
          {TYPES.map((face) => (
            <OptionButton
              key={face}
              wide
              pressed={look.typefaces === face}
              onPick={() => {
                set({ typefaces: face });
              }}
            >
              <span className="setup-option__name">{tk(TYPE_WORD[face].name)}</span>
              <span className="setup-option__faces">{tk(TYPE_WORD[face].faces)}</span>
            </OptionButton>
          ))}
        </div>
      </div>
    </PageLayout>
  );
}
