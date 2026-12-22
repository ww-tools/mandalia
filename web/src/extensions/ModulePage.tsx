// The full page of a module's `nav` entry.
import { EmptyState } from '../ui/States.tsx';
import { useNavigate, useParams } from '../app/router.tsx';
import { useWords } from '../words/index.ts';
import { useContributions } from './ExtensionProvider.tsx';
import { ExtensionSlot } from './ExtensionSlot.tsx';

export function ModulePage(): React.JSX.Element {
  const { t } = useWords();
  const navigate = useNavigate();
  const { id } = useParams();
  const moduleId = id ?? '';
  const mine = useContributions('nav').find((c) => c.moduleId === moduleId);
  if (mine === undefined) {
    return (
      <EmptyState
        sentence={t('extensions.page.missing')}
        action={{
          label: t('extensions.page.missing_button'),
          onClick: () => {
            navigate('/');
          },
        }}
      />
    );
  }
  return (
    <div className="ext-page">
      <h1>{mine.label}</h1>
      <ExtensionSlot slot="nav" moduleId={moduleId} />
    </div>
  );
}
