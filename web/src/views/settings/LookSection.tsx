// Look: everything in the person's own file, with a live preview. A choice applies at once: no restart and no
// confirmation (spec 10 section 3.7). The mark is the logo and is not offered.
import { Entry, RuledList } from '../../ui/index.ts';
import { useWords } from '../../words/index.ts';
import { SectionFields } from './SectionFields.tsx';

function Preview(): React.JSX.Element {
  const { t } = useWords();
  return (
    <section className="set-preview" aria-label={t('look.preview.title')}>
      <h3>{t('look.preview.title')}</h3>
      <div aria-hidden="true">
        <RuledList label={t('look.preview.title')}>
          <Entry title={t('look.preview.need_item')} detail={`${t('look.preview.need_line')} ${t('look.preview.need_wait')}`} state="needs_you" />
          <Entry title={`${t('look.preview.activity_actor')} ${t('look.preview.activity_line')}`} detail={t('look.preview.stuck_on')} state="stuck" />
        </RuledList>
        <div className="set-actions">
          <span className="ui-btn ui-btn--main">{t('look.preview.approve')}</span>
          <span className="ui-btn ui-btn--second">{t('look.preview.show')}</span>
        </div>
      </div>
    </section>
  );
}

export function LookSection(): React.JSX.Element {
  const { t } = useWords();
  return (
    <>
      <p>{t('settings.look.intro')}</p>
      <Preview />
      <SectionFields section="look" />
      <p className="set-note">{t('settings.look.mark_note')}</p>
    </>
  );
}
