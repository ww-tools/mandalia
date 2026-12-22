// The frame: providers, the top bar, banners, the page for the current route, and the status line.
import { useEffect } from 'react';
import { ApiProvider, useApi } from '../api/context.tsx';
import type { ApiClient } from '../api/client.ts';
import { StreamProvider } from '../api/stream.tsx';
import { ExtensionProvider } from '../extensions/ExtensionProvider.tsx';
import type { Importer } from '../extensions/loader.ts';
import { PreferencesProvider } from '../theme/preferences.tsx';
import { EmptyState } from '../ui/States.tsx';
import { useWords } from '../words/index.ts';
import { Banners } from './Banners.tsx';
import { ErrorBoundary } from './ErrorBoundary.tsx';
import { allRoutes } from './routes.ts';
import { RouterProvider, useNavigate, useRoute } from './router.tsx';
import type { LocationSource, RouteDef } from './router.tsx';
import { ShellProvider } from './shell.tsx';
import { StatusLine } from './StatusLine.tsx';
import { StatusProvider } from './status.tsx';
import { TopBar } from './TopBar.tsx';

function Page(): React.JSX.Element {
  const { t, tk } = useWords();
  const api = useApi();
  const { route, path } = useRoute();
  const navigate = useNavigate();

  useEffect(() => {
    document.title = route === null ? t('app.name') : `${tk(route.title)} - ${t('app.name')}`;
  }, [route, t, tk]);

  // The first time, the window shows setup; after that it shows Home (spec 11-app section 3).
  useEffect(() => {
    if (path !== '/') return;
    let live = true;
    api
      .call('GET /setup')
      .then((s) => {
        if (live && s.first_run) navigate('/setup', { replace: true });
      })
      .catch(() => undefined);
    return () => {
      live = false;
    };
  }, [api, path, navigate]);

  const Component = route?.component;
  const content =
    Component === undefined ? (
      <EmptyState
        sentence={`${t('app.route.missing.title')} ${t('app.route.missing.body')}`}
        action={{
          label: t('app.route.missing.button'),
          onClick: () => {
            navigate('/');
          },
        }}
      />
    ) : (
      <Component />
    );
  const guarded = (
    <ErrorBoundary
      key={path}
      onHome={() => {
        navigate('/');
      }}
    >
      {content}
    </ErrorBoundary>
  );

  if (route?.frame === 'bare') {
    return (
      <div className="app app--bare">
        <a className="skip-link" href="#main">
          {t('ui.skip_to_content')}
        </a>
        <main id="main" className="app__main app__main--bare">
          {guarded}
        </main>
      </div>
    );
  }
  return (
    <div className="app">
      <a className="skip-link" href="#main">
        {t('ui.skip_to_content')}
      </a>
      <TopBar />
      <Banners />
      <main id="main" className="app__main">
        {guarded}
      </main>
      <StatusLine />
    </div>
  );
}

export interface AppProps {
  client?: ApiClient;
  source?: LocationSource;
  /** Replace the route list, for tests of one view. */
  routes?: readonly RouteDef[];
  /** Turn the event stream off. */
  stream?: boolean;
  /** Replace how a module's code is brought in, for tests of extensions. */
  importer?: Importer;
}

export function App({ client, source, routes = allRoutes, stream = true, importer }: AppProps): React.JSX.Element {
  return (
    <ApiProvider {...(client === undefined ? {} : { client })}>
      <PreferencesProvider>
        <StreamProvider enabled={stream}>
          <StatusProvider>
            <ShellProvider>
              <RouterProvider routes={routes} {...(source === undefined ? {} : { source })}>
                <ExtensionProvider {...(importer === undefined ? {} : { importer })}>
                  <Page />
                </ExtensionProvider>
              </RouterProvider>
            </ShellProvider>
          </StatusProvider>
        </StreamProvider>
      </PreferencesProvider>
    </ApiProvider>
  );
}
