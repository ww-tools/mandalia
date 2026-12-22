// Services: state, restarts, broken, switch on and off (asked once), and the link through the gateway.
// enforces: U4, U6, U8
import { screen, waitFor, within } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { renderAdvanced } from './testing.tsx';
import { isGatewayPath } from './Services.tsx';

describe('the service list', () => {
  it('shows each service with its state in words, its restarts and, when it is broken, why', async () => {
    renderAdvanced('/advanced/services');
    const list = await screen.findByRole('list', { name: 'Services' });
    const [site, api, docs] = within(list).getAllByRole('listitem');
    expect(site).toHaveTextContent('Running since');
    expect(site).not.toHaveTextContent('Restarts in the last hour');
    expect(api).toHaveTextContent('Broken');
    expect(api).toHaveTextContent('Restarts in the last hour: 4');
    expect(api).toHaveTextContent('the database is not reachable');
    expect(docs).toHaveTextContent('Switched off');
  });

  it('also shows the smaller list the shared seed has', async () => {
    renderAdvanced('/advanced/services', { data: 'shared' });
    const list = await screen.findByRole('list', { name: 'Services' });
    expect(within(list).getAllByRole('listitem')).toHaveLength(1);
    expect(within(list).getByText('The site, running')).toBeInTheDocument();
  });

  it('links to a running service through the gateway, and only to a running one', async () => {
    renderAdvanced('/advanced/services');
    await screen.findByRole('list', { name: 'Services' });
    const link = screen.getByRole('link', { name: 'Open Preview of my-site through the gateway' });
    expect(link).toHaveAttribute('href', '/svc/my-site/');
    expect(link).toHaveAttribute('rel', expect.stringContaining('noopener'));
    expect(screen.queryByRole('link', { name: /Open Shop API/ })).not.toBeInTheDocument();
    expect(screen.queryByRole('link', { name: /Open Docs preview/ })).not.toBeInTheDocument();
  });

  it('links only to a path on the kernel itself, never to another site or a script', () => {
    // enforces: A26-safe-links
    expect(isGatewayPath('/svc/my-site/')).toBe(true);
    expect(isGatewayPath('https://elsewhere.example/')).toBe(false);
    expect(isGatewayPath('//elsewhere.example/')).toBe(false);
    expect(isGatewayPath('javascript:alert(1)')).toBe(false);
  });

  it('asks once before it switches a service off, names what is lost, and puts the safe choice first', async () => {
    // enforces: U6
    const { user, kernel } = renderAdvanced('/advanced/services');
    await screen.findByRole('list', { name: 'Services' });
    await user.click(screen.getByRole('button', { name: 'Switch off Preview of my-site' }));
    const dialog = await screen.findByRole('dialog', { name: 'Switch off Preview of my-site?' });
    expect(dialog).toHaveTextContent('The service stops now');
    const keep = within(dialog).getByRole('button', { name: 'Keep it on' });
    expect(keep).toHaveFocus();
    await user.click(keep);
    expect(kernel.calls.some((c) => c.path.endsWith('/disable'))).toBe(false);
    await user.click(screen.getByRole('button', { name: 'Switch off Preview of my-site' }));
    await user.click(await screen.findByRole('button', { name: 'Switch it off' }));
    await waitFor(() => {
      expect(kernel.calls.some((c) => c.method === 'POST' && c.path === '/services/svc-site/disable')).toBe(true);
    });
    await waitFor(() => {
      expect(screen.getByRole('button', { name: 'Switch on Preview of my-site' })).toBeInTheDocument();
    });
    expect(screen.queryByRole('link', { name: /Open Preview of my-site/ })).not.toBeInTheDocument();
  });

  it('switches a service on without asking, with the keyboard', async () => {
    const { user, kernel } = renderAdvanced('/advanced/services');
    await screen.findByRole('list', { name: 'Services' });
    const on = screen.getByRole('button', { name: 'Switch on Docs preview' });
    on.focus();
    await user.keyboard('{Enter}');
    await waitFor(() => {
      expect(kernel.calls.some((c) => c.path === '/services/svc-docs/enable')).toBe(true);
    });
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
    expect(await screen.findByRole('button', { name: 'Switch off Docs preview' })).toBeInTheDocument();
  });

  it('shows an error with a fix button when a change fails, and keeps the service', async () => {
    // enforces: U4
    const { user, kernel } = renderAdvanced('/advanced/services');
    await screen.findByRole('list', { name: 'Services' });
    kernel.failNext('POST', '/services/svc-docs/enable', 'server_error', 500);
    await user.click(screen.getByRole('button', { name: 'Switch on Docs preview' }));
    const alert = await screen.findByRole('alert');
    expect(within(alert).getByRole('button')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Switch on Docs preview' })).toBeInTheDocument();
  });

  it('says what to do first when there are no services, with one button', async () => {
    // enforces: U4
    renderAdvanced('/advanced/services', { scenario: 'empty' });
    expect(await screen.findByText(/No project has a service yet/)).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Open the projects' })).toBeInTheDocument();
  });

  it('shows an error with its fix button when the list cannot be read', async () => {
    // enforces: U4
    renderAdvanced('/advanced/services', { scenario: 'error:server_error' });
    const alert = await screen.findByRole('alert');
    expect(within(alert).getByRole('button')).toBeInTheDocument();
  });
});
