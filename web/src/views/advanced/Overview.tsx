// The Advanced home: one line for each Advanced view. Advanced is a set of views, not a mode (U8).
import { RuledList, Entry } from '../../ui/index.ts';
import { useNavigate } from '../../app/router.tsx';
import { useWords } from '../../words/index.ts';
import type { WordKey } from '../../words/index.ts';
import { AdvancedPage, SECTIONS } from './shared.tsx';
import type { SectionId } from './shared.tsx';

const ABOUT: Record<Exclude<SectionId, 'overview'>, WordKey> = {
  tickets: 'advanced.overview.tickets',
  runs: 'advanced.overview.runs',
  services: 'advanced.overview.services',
  schedules: 'advanced.overview.schedules',
  budget: 'advanced.overview.budget',
  system: 'advanced.overview.system',
};

export function Overview(): React.JSX.Element {
  const { t, tk } = useWords();
  const navigate = useNavigate();
  return (
    <AdvancedPage heading={t('advanced.title')} current="overview" intro={t('advanced.overview.intro')}>
      <RuledList label={t('advanced.overview.list')}>
        {SECTIONS.flatMap((s) =>
          s.id === 'overview'
            ? []
            : [
                <Entry
                  key={s.id}
                  title={tk(s.label)}
                  detail={tk(ABOUT[s.id])}
                  onClick={() => {
                    navigate(s.to);
                  }}
                />,
              ],
        )}
      </RuledList>
    </AdvancedPage>
  );
}
