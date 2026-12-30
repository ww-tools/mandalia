# mandalia

mandalia turns an idea into a working app, on your own computer. You describe what you want in plain words. It asks a few questions, shows you a plan with pictures of the screens, and then has Claude build it. You don't need to know how to program.

**[Download the newest version](https://github.com/ww-tools/mandalia/releases/latest)**

![A plan in mandalia, with a list of what the app does on the left and a picture of its first screen on the right](docs/pictures/plan.png)

## How it works

1. **Describe your idea.** One sentence is enough, such as "a page where my book club votes on the next book".
2. **Answer a few questions.** Each one has answers you can click.
3. **Approve the plan.** You see what the app will do, what it leaves out, and what each screen looks like. Ask for changes until it's right.
4. **Watch it get built.** The work is split into tickets on a board. Tickets that don't depend on each other are built at the same time. Each one is tested and reviewed before it becomes part of your app.
5. **Open your app.** It runs in your browser. Ask for a change whenever you like, and mandalia plans and builds that too.

mandalia fixes failed work by itself. It comes to you only for decisions that are yours, such as how something should behave or whether to put it online.

![The board in mandalia, with tickets in columns from Backlog to Done](docs/pictures/board.png)

## What you can make

- **Apps for yourself**, such as a PDF editor, a tracker or a calculator. They run on your computer and open only there.
- **Public websites**, published through your own free Cloudflare account.
- **Claude artifacts**, published as a page in your own Claude account.

Nothing goes online until you say yes. Apps have no user accounts and can't take payments.

## What you need

- Windows 11, or Windows 10 version 22H2
- At least 8 GB of memory and 15 GB of free disk space
- A paid Claude plan that includes Claude Code. Building uses your plan's allowance, and mandalia keeps 20% of it free for your own chats unless you change that.
- Docker Desktop and Git. The installer offers to install them if they're missing.

Two things haven't been tried yet: the Mac installer, and installing on a computer that doesn't have Docker. If Docker gives you trouble, install [Docker Desktop](https://www.docker.com/products/docker-desktop) yourself first.

## Install it

1. Download `mandalia-setup.zip` from the [newest release](https://github.com/ww-tools/mandalia/releases/latest) and unpack it.
2. Double-click `install.cmd`. It shows what it will do and asks before it changes anything, then downloads about 0.8 GB. Windows may show a warning first, because the installer isn't signed.
3. Open mandalia from the shortcut on your desktop and sign in to Claude when it asks.

To update later, open **Settings**, then **Backups and updates**, and press **Look for a newer version**.

To remove mandalia, run this in PowerShell:

```powershell
powershell -ExecutionPolicy Bypass -File "$HOME\.mandalia\uninstall.ps1"
```

This also removes your tickets and whatever you saved inside your apps. The folder with your apps' files stays, and a last backup is put in your Documents folder.

## Where your things are kept

Your apps run on your computer and are kept there. Their files are in the folder `mandalia` in your user folder, and what you save inside an app is kept by Docker. mandalia has no server of its own. To plan and build, Claude reads your idea and the app's code, so those are sent to Anthropic through your Claude account.

Claude works in a sealed space on your computer. It can reach the project it's working on, but not the rest of your files.

If you connect your GitHub account in Settings, every product also gets a private repository of its own there (GitHub's name for the place that holds a project's files and their history), and mandalia keeps it up to date. Nobody else can see it, unless it is a library you chose to publish for everyone (on its page, under How it runs). Before anything is sent, mandalia looks for keys such as sign-in codes for other services, and asks you if it finds one. A product you brought in yourself gets none unless you switch it on, and removing a product or disconnecting leaves what is on GitHub.

## Use it on your phone

Open **Settings**, then **Phone**, and press **Connect your phone**. It uses [Tailscale](https://tailscale.com), a private network between your own devices that is free for personal use. You sign in and accept its terms there; mandalia never asks for a key. If your Tailscale account needs secure addresses (HTTPS) switched on, the page leads you there. The name of the computer (`mandalia`) and of your Tailscale network then appear in a public list of certificates.

On the phone, install Tailscale from the App Store or Google Play, sign in with the same account, and open the address or point the camera at the code. It works at home and away while your computer is on and awake with Docker running. Nothing is opened to the internet: only your own devices reach it.

Tailscale signs a computer out after 180 days unless you choose **Disable key expiry** for it on its Machines page. **Disconnect** on the same page removes everything again.

## Use it from Claude Code

If you have Claude Code, the installer adds a mandalia plugin to it. You can then say things like "add a ticket to my PDF editor" in a chat, and mandalia builds it.

## About the code here

The engine is written in Rust and lives in `crates/`. The browser app is in `web/`, the installers are in `install/`, and the starting point for every new app is in `template/`. `docs/decisions.md` explains the choices behind it.

mandalia builds its own changes too, as tickets on its own board. The earlier version of mandalia is still in this repository's history.
