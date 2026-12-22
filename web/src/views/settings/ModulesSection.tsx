// Modules: turn on and off. With none, mandalia still works fully.
import { useRef } from 'react';
import { useAction, useResource } from '../../api/hooks.ts';
import type { ModuleInfo } from '../../api/types.ts';
import { StateSign } from '../../signs/index.tsx';
import { Button, EmptyState, Entry, ErrorState, Loading, RuledList } from '../../ui/index.ts';
import { hasWord, useWords } from '../../words/index.ts';
import { SectionFields } from './SectionFields.tsx';

function ModuleEntry({ module, onToggle }: { module: ModuleInfo; onToggle: (m: ModuleInfo) => void }): React.JSX.Element {
  const { t, tk } = useWords();
  const perms = module.permissions.map((p) => (hasWord(`settings.modules.perm.${p}`) ? tk(`settings.modules.perm.${p}`) : p));
  return (
    <Entry title={module.name} detail={t('settings.modules.version', { version: module.version })}>
      <div className="set-facts">
        <p className="set-state" data-state={module.state}>
          {module.state === 'failing' && <StateSign kind="stuck" />}
          {module.state === 'running' && <StateSign kind="ok" />}
          <span>{tk(`settings.modules.state.${module.state}`)}</span>
        </p>
        <p>{perms.length === 0 ? t('settings.modules.no_perms') : t('settings.modules.perms', { list: perms.join(', ') })}</p>
        <div className="set-actions">
          <Button
            variant="second"
            onClick={() => {
              onToggle(module);
            }}
          >
            {module.enabled ? t('settings.modules.off') : t('settings.modules.on')}
            {' '}<span className="set-visually-hidden">{module.name}</span>
          </Button>
        </div>
      </div>
    </Entry>
  );
}

export function ModulesSection(): React.JSX.Element {
  const { t } = useWords();
  const { resource, reload } = useResource(async (c, signal) => (await c.call('GET /modules', { query: { limit: 200 }, signal })).items, [], { refreshOn: ['module.'] });
  const toggle = useAction((c, m: ModuleInfo) => (m.enabled ? c.call('POST /modules/{id}/disable', { params: { id: m.id } }) : c.call('POST /modules/{id}/enable', { params: { id: m.id } })));
  const tried = useRef<ModuleInfo | null>(null);
  const switchModule = (m: ModuleInfo): void => {
    if (toggle.action.state === 'running') return;
    tried.current = m;
    void toggle.run(m).then(reload);
  };
  let list: React.JSX.Element;
  if (resource.state === 'loading') list = <Loading />;
  else if (resource.state === 'error') list = <ErrorState error={resource.error} onRetry={reload} />;
  else if (resource.data.length === 0) list = <EmptyState sentence={t('settings.modules.empty')} action={{ label: t('settings.modules.reload'), onClick: reload }} />;
  else
    list = (
      <RuledList label={t('settings.section.modules')}>
        {resource.data.map((m) => (
          <ModuleEntry
            key={m.id}
            module={m}
            onToggle={switchModule}
          />
        ))}
      </RuledList>
    );
  return (
    <>
      {list}
      {toggle.action.state === 'failed' && (
        <ErrorState
          error={toggle.action.error}
          onRetry={() => {
            if (tried.current !== null) switchModule(tried.current);
          }}
          handlers={{
            reload: () => {
              toggle.reset();
              reload();
            },
          }}
        />
      )}
      <SectionFields section="modules" />
    </>
  );
}
