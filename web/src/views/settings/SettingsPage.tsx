// Settings (spec 11-app section 5, A22). Every section of the table, with the generated fields of the one schema, and
// the controls that belong to the section: accounts, roles, workers, modules, backups, history, flags, about.
import { useState } from 'react';
import { useNavigate, useRoute } from '../../app/router.tsx';
import { useResource } from '../../api/hooks.ts';
import type { ConfigSectionId } from '../../api/types.ts';
import { ExtensionSlot } from '../../extensions/ExtensionSlot.tsx';
import { useContributions } from '../../extensions/ExtensionProvider.tsx';
import { EmptyState, ErrorState, Loading } from '../../ui/index.ts';
import { hasWord, useWords } from '../../words/index.ts';
import { AboutSection } from './AboutSection.tsx';
import { AdvancedSection } from './AdvancedSection.tsx';
import { AgentsSection } from './AgentsSection.tsx';
import { BackupsSection } from './BackupsSection.tsx';
import { FoldersSection } from './FoldersSection.tsx';
import { SettingsFormProvider, useSettingsForm } from './form.tsx';
import { HistorySection } from './HistorySection.tsx';
import { LookSection } from './LookSection.tsx';
import { ModulesSection } from './ModulesSection.tsx';
import { ProviderSection } from './ProviderSection.tsx';
import { RestartRow } from './RestartRow.tsx';
import { SaveBar } from './SaveBar.tsx';
import { SectionFields } from './SectionFields.tsx';
import { SecretsProvider } from './secrets.tsx';
import { SpendingSection } from './SpendingSection.tsx';
import { WorkersSection } from './WorkersSection.tsx';

function SectionBody({ id, onRestartNeeded }: { id: string; onRestartNeeded: () => void }): React.JSX.Element {
  switch (id) {
    case 'folders':
      return <FoldersSection />;
    case 'ai_provider':
      return <ProviderSection kind="runtime" />;
    case 'code_host':
      return <ProviderSection kind="forge" />;
    case 'agents':
      return <AgentsSection />;
    case 'spending':
      return <SpendingSection />;
    case 'workers':
      return <WorkersSection />;
    case 'look':
      return <LookSection />;
    case 'modules':
      return <ModulesSection />;
    case 'backups':
      return <BackupsSection onRestartNeeded={onRestartNeeded} />;
    case 'history':
      return <HistorySection />;
    case 'advanced':
      return <AdvancedSection />;
    case 'about':
      return <AboutSection />;
    default:
      // general, automation, and any section a newer schema adds: just its generated fields
      return <SectionFields section={id as ConfigSectionId} />;
  }
}

function Inner({ sectionId }: { sectionId: string }): React.JSX.Element {
  const { t, tk } = useWords();
  const navigate = useNavigate();
  const form = useSettingsForm();
  const [restartAfterRestore, setRestartAfterRestore] = useState(false);

  // History is not a key of the schema; it sits after Backups.
  const sections = form.schema.sections.flatMap((s) => (s.id === 'backups' ? [s, { id: 'history', label: t('settings.section.history'), help: t('settings.history.intro'), level: 'simple' as const }] : [s]));
  const current = sections.find((s) => s.id === sectionId);
  // Sections that modules add come after the built-in ones: `module-<id>`.
  const fromModules = useContributions('settings.section');
  const moduleSection = fromModules.find((c) => `module-${c.moduleId}` === sectionId);
  const labelOf = (id: string, fallback: string): string => (hasWord(`settings.section.${id}`) ? tk(`settings.section.${id}`) : fallback);

  return (
    <div className="set-page">
      <h1>{t('settings.title')}</h1>
      <RestartRow
        pending={restartAfterRestore}
        onRestarted={() => {
          setRestartAfterRestore(false);
        }}
      />
      <div className="set-layout">
        <nav aria-label={t('settings.nav_label')} className="set-nav">
          <ul>
            {sections.map((s) => (
              <li key={s.id}>
                <a
                  href={`#/settings/${s.id}`}
                  className="set-nav__link"
                  aria-current={s.id === sectionId ? 'page' : undefined}
                  onClick={(e) => {
                    e.preventDefault();
                    navigate(`/settings/${s.id}`);
                  }}
                >
                  {labelOf(s.id, s.label)}
                </a>
              </li>
            ))}
            {fromModules.map((c) => (
              <li key={`${c.moduleId}:${c.element}`}>
                <a
                  href={`#/settings/module-${c.moduleId}`}
                  className="set-nav__link"
                  aria-current={`module-${c.moduleId}` === sectionId ? 'page' : undefined}
                  onClick={(e) => {
                    e.preventDefault();
                    navigate(`/settings/module-${c.moduleId}`);
                  }}
                >
                  {c.label}
                </a>
              </li>
            ))}
          </ul>
        </nav>
        <div className="set-main">
          {moduleSection !== undefined ? (
            <section aria-labelledby="set-heading">
              <h2 id="set-heading">{moduleSection.label}</h2>
              <ExtensionSlot slot="settings.section" moduleId={moduleSection.moduleId} />
            </section>
          ) : current === undefined ? (
            <EmptyState
              sentence={t('settings.section.missing')}
              action={{
                label: t('settings.section.missing_button'),
                onClick: () => {
                  navigate('/settings/general');
                },
              }}
            />
          ) : (
            <section aria-labelledby="set-heading">
              <h2 id="set-heading">{labelOf(current.id, current.label)}</h2>
              {current.id !== 'history' && <p className="set-lead">{current.help}</p>}
              <SectionBody
                id={current.id}
                onRestartNeeded={() => {
                  setRestartAfterRestore(true);
                }}
              />
            </section>
          )}
          <SaveBar current={sectionId} />
        </div>
      </div>
    </div>
  );
}

export function SettingsPage(): React.JSX.Element {
  const sectionId = useRoute().path.split('/')[2] ?? 'general';
  const schema = useResource((c, signal) => c.call('GET /config/schema', { signal }), []);
  const config = useResource((c, signal) => c.call('GET /config', { signal }), []);
  if (schema.resource.state === 'error')
    return (
      <ErrorState
        error={schema.resource.error}
        onRetry={() => {
          schema.reload();
          config.reload();
        }}
      />
    );
  if (config.resource.state === 'error')
    return (
      <ErrorState
        error={config.resource.error}
        onRetry={() => {
          schema.reload();
          config.reload();
        }}
      />
    );
  if (schema.resource.state !== 'ready' || config.resource.state !== 'ready') return <Loading />;
  return (
    <SettingsFormProvider schema={schema.resource.data} initial={config.resource.data}>
      <SecretsProvider>
        <Inner sectionId={sectionId} />
      </SecretsProvider>
    </SettingsFormProvider>
  );
}
