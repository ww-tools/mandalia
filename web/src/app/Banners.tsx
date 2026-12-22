import { useEffect, useRef, useState } from 'react';
import type { Banner } from '../api/types.ts';
import { useApi } from '../api/context.tsx';
import { useConnection } from '../api/stream.tsx';
import { useFormat } from '../format/useFormat.ts';
import { Button } from '../ui/Button.tsx';
import { useWords } from '../words/index.ts';
import { useNavigate } from './router.tsx';
import { useStatus } from './status.tsx';

function BannerLine({ banner }: { banner: Banner }): React.JSX.Element {
  const { t } = useWords();
  const navigate = useNavigate();
  const api = useApi();
  const { refresh } = useStatus();
  switch (banner.kind) {
    case 'problem':
      return (
        <>
          <span>{banner.summary}</span>
          <Button
            variant="text"
            onClick={() => {
              navigate('/advanced/system');
            }}
          >
            {t('app.banner.problem_open')}
          </Button>
        </>
      );
    case 'config_undone':
      return <span>{t('app.banner.config_undone', { label: banner.label })}</span>;
    case 'restart_needed':
      return (
        <>
          <span>{t('app.banner.restart_needed')}</span>
          <Button
            variant="text"
            onClick={() => {
              void api.call('POST /restart').then(() => {
                refresh();
              });
            }}
          >
            {t('app.banner.restart')}
          </Button>
        </>
      );
    case 'upgrade_ready':
      return (
        <>
          <span>{t('app.banner.upgrade_ready', { version: banner.version })}</span>
          <Button
            variant="text"
            onClick={() => {
              navigate('/settings/about');
            }}
          >
            {t('app.banner.upgrade_open')}
          </Button>
        </>
      );
  }
}

/**
 * Messages above the page. "mandalia has not answered since <time>" appears when the event stream drops
 * (spec 03 section 10); the other banners come from the kernel's status.
 */
export function Banners(): React.JSX.Element | null {
  const { t } = useWords();
  const fmt = useFormat();
  const connection = useConnection();
  const { status, refresh } = useStatus();
  const [backNotice, setBackNotice] = useState(false);
  const was = useRef(connection.state);
  useEffect(() => {
    if (was.current === 'dropped' && connection.state === 'open') {
      setBackNotice(true);
      const timer = setTimeout(() => {
        setBackNotice(false);
      }, 4000);
      was.current = connection.state;
      return () => {
        clearTimeout(timer);
      };
    }
    was.current = connection.state;
    return undefined;
  }, [connection.state]);
  const banners = status?.banners ?? [];
  if (connection.state !== 'dropped' && !backNotice && banners.length === 0) return null;
  return (
    <div className="banners">
      {connection.state === 'dropped' && (
        <div className="banner banner--unreachable" role="alert">
          <span>{t('app.banner.unreachable', { time: fmt.time(connection.since) })}</span>
          <Button variant="text" onClick={refresh}>
            {t('app.banner.unreachable_retry')}
          </Button>
        </div>
      )}
      {backNotice && (
        <div className="banner" role="status">
          <span>{t('app.banner.back')}</span>
        </div>
      )}
      {banners.map((b) => (
        <div key={b.id} className="banner" role="status">
          <BannerLine banner={b} />
        </div>
      ))}
    </div>
  );
}
