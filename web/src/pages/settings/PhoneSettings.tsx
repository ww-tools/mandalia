import { type ReactNode, useState } from "react";
import { Button, When, Working } from "../../../../vendor/petal/ui";
import type { Phone } from "../../api/shapes.ts";
import { fetched, send, useQuery } from "../../data/cache.ts";
import { Section } from "../../parts/Section.tsx";
import { qr } from "./qr.ts";

const connect = (): Promise<unknown> => send("POST", "/phone/connect", undefined, ["state"]);
const disconnect = (): Promise<unknown> => send("DELETE", "/phone", undefined, ["state"]);

/** Said before anything that leads there. */
const PUBLIC = "The name of this computer (mandalia) and your Tailscale network’s name then appear in a public list of certificates. This lets nobody in.";

/** Dark on white whatever the light, as a camera expects, with its quiet edge. */
function Code({ address }: { address: string }) {
  const rows = qr(address);
  if (rows === null) return null;
  const path = rows.flatMap((row, y) => row.map((dark, x) => (dark ? `M${x} ${y}h1v1h-1z` : ""))).join("");
  const side = rows.length + 8;
  return (
    <svg className="phone-code" viewBox={`-4 -4 ${side} ${side}`} role="img" aria-label="QR code of the address">
      <rect x="-4" y="-4" width={side} height={side} />
      <path d={path} />
    </svg>
  );
}

/** How long it has been is counted from when this page first showed it. */
function Waiting({ what }: { what: string }) {
  const [since] = useState(() => Date.now());
  return <Working what={what} since={since} />;
}

/** A step that is done at Tailscale's own page. */
function AtTailscale({ link, waiting = "Waiting for you at Tailscale", children }: { link: string | null; waiting?: string; children?: ReactNode }) {
  return (
    <>
      {children}
      <div className="across">
        {link === null ? (
          <Button kind="main" onPress={connect}>
            Sign in
          </Button>
        ) : (
          <a className="button main" href={link} target="_blank" rel="noreferrer">
            Open Tailscale
          </a>
        )}
        <Button kind="bare" onPress={disconnect}>
          Cancel
        </Button>
      </div>
      {link !== null && <Waiting what={waiting} />}
    </>
  );
}

function Disconnect() {
  return (
    <p>
      <Button onPress={disconnect}>Disconnect</Button>
    </p>
  );
}

function Connected({ address }: { address: string }) {
  return (
    <>
      <Section name="Address">
        <p className="good">Your phone can reach mandalia and your products.</p>
        <Code address={address} />
        <p>
          <a className="phone-address" href={address}>
            {address}
          </a>
        </p>
      </Section>
      <Section name="On your phone">
        <ol className="phone-steps">
          <li>Install Tailscale from the App Store or Google Play.</li>
          <li>Sign in there with the same account as here.</li>
          <li>Point the camera at the code, or open the address.</li>
        </ol>
        <p className="soft">This works at home and away, while this computer is on and awake with Docker running.</p>
      </Section>
      <Section name="Stop using it" unnamed>
        <p className="soft">Disconnecting ends the address: your phone can then no longer open mandalia.</p>
        <Disconnect />
      </Section>
    </>
  );
}

function Shown({ phone }: { phone: Phone }) {
  switch (phone.state) {
    case "off":
      return (
        <Section name="Your phone">
          <p>
            Open mandalia and your products on your phone, at home and away. Only devices signed in with your own account can reach them. Nothing is opened to
            the internet.
          </p>
          <p>This uses Tailscale, a private network between your own devices, free for personal use. You sign in and accept its terms at Tailscale.</p>
          <p className="soft">{PUBLIC}</p>
          <p>
            <Button kind="main" onPress={connect}>
              Connect your phone
            </Button>
          </p>
        </Section>
      );
    case "starting":
      return (
        <Section name="Getting ready">
          <Waiting what="Starting. The first time takes a few minutes." />
          <p>
            <Button kind="bare" onPress={disconnect}>
              Cancel
            </Button>
          </p>
        </Section>
      );
    case "sign_in":
      return (
        <Section name="Sign-in">
          <AtTailscale link={phone.link}>
            <p>
              Sign in on Tailscale’s page. If you have no account there yet, you can make one on the same page. Use one you can also sign in with on your phone.
            </p>
          </AtTailscale>
        </Section>
      );
    case "approve":
      return (
        <Section name="Next step">
          <AtTailscale link={phone.link}>
            <p>Your Tailscale account lets a new device in only after you agree. On Tailscale’s page, approve “mandalia”.</p>
          </AtTailscale>
        </Section>
      );
    case "https":
      return (
        <Section name="Next step">
          <AtTailscale link={phone.link}>
            <p>Your Tailscale account has to switch on secure addresses (“HTTPS”) once.</p>
            <p>Before you do: {PUBLIC.charAt(0).toLowerCase() + PUBLIC.slice(1)}</p>
          </AtTailscale>
        </Section>
      );
    case "connected":
      return <Connected address={phone.address ?? ""} />;
    case "signed_out":
      return (
        <Section name="Sign in again">
          <AtTailscale link={phone.link}>
            <p className="stuck">Tailscale signed this computer out, so your phone cannot reach mandalia. Sign in again to go on.</p>
            <p className="soft">
              This happens when you sign out, and also after 180 days. To stop the second, open “Machines” at Tailscale after signing in and choose “Disable key
              expiry” for “mandalia”.
            </p>
          </AtTailscale>
        </Section>
      );
    case "unreachable":
      return (
        <Section name="No connection">
          <p className="stuck">Tailscale cannot be reached just now, so your phone may not reach mandalia.</p>
          <p>Check that this computer is online. mandalia keeps trying by itself. If this stays, disconnect and connect again.</p>
          <Disconnect />
        </Section>
      );
    case "failed":
      return (
        <Section name="It did not start">
          <p className="stuck">The connection to Tailscale could not be started.</p>
          <p>Check that this computer is online, then try again.</p>
          <div className="across">
            <Button kind="main" onPress={connect}>
              Try again
            </Button>
            <Button kind="bare" onPress={disconnect}>
              Cancel
            </Button>
          </div>
        </Section>
      );
  }
}

export function PhoneSettings() {
  return (
    <When {...fetched(useQuery<Phone>("/phone"))} rows={3}>
      {(phone) => <Shown phone={phone} />}
    </When>
  );
}
