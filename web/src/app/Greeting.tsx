import { greetingPeriod } from '../format/index.ts';
import { usePreferences } from '../theme/preferences.tsx';
import { useWords } from '../words/index.ts';

/**
 * "Good evening, Wren." The name is plain text, never markup, and an empty name or a switched-off greeting
 * gives a greeting without one (spec 10 section 3.7). Views place it; the frame does not.
 */
export function Greeting({ now = new Date() }: { now?: Date }): React.JSX.Element {
  const { t } = useWords();
  const { personal } = usePreferences();
  const period = greetingPeriod(now);
  const name = personal.you.name.trim();
  const useName = personal.you.greeting && name !== '';
  const text = useName
    ? t(`app.greeting.${period}`, { name })
    : t(`app.greeting.${period}_plain`);
  return <p className="greeting">{text}</p>;
}
