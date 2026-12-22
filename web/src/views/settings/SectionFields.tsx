// The generated part of every section: each field the schema puts in the section, in schema order. Fields marked
// Advanced sit under "More settings" in a Simple section.
import type { ConfigSectionId } from '../../api/types.ts';
import { useWords } from '../../words/index.ts';
import { FieldRow } from './FieldRow.tsx';
import { useSettingsForm } from './form.tsx';

export function SectionFields({ section }: { section: ConfigSectionId }): React.JSX.Element | null {
  const { t } = useWords();
  const { schema } = useSettingsForm();
  const fields = schema.fields.filter((f) => f.section === section);
  const wholeSectionAdvanced = schema.sections.find((s) => s.id === section)?.level === 'advanced';
  const simple = wholeSectionAdvanced ? fields : fields.filter((f) => f.level === 'simple');
  const more = wholeSectionAdvanced ? [] : fields.filter((f) => f.level === 'advanced');
  if (fields.length === 0) return null;
  return (
    <div className="set-fields">
      {simple.map((f) => (
        <FieldRow key={f.key} field={f} />
      ))}
      {more.length > 0 && (
        <details className="set-more">
          <summary>{t('settings.more')}</summary>
          <p className="set-note">{t('settings.more_hint')}</p>
          {more.map((f) => (
            <FieldRow key={f.key} field={f} />
          ))}
        </details>
      )}
    </div>
  );
}
