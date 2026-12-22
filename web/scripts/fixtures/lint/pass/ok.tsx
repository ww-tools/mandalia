import { t } from './words';
export function Ok() {
  return <p aria-label={t('a')}>{t('b')} {' '}<span lang="en">{t('c')}</span></p>;
}
