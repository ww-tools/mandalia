# Where every step and every product runs. Nothing in it belongs to one person.
FROM node:26.15.1-trixie-slim
ENV PLAYWRIGHT_BROWSERS_PATH=/opt/browsers
RUN apt-get update && apt-get install -y --no-install-recommends git ca-certificates procps ripgrep time fonts-liberation fonts-noto-core fonts-noto-color-emoji \
 && rm -rf /var/lib/apt/lists/*
COPY template /opt/mandalia/template
# The browser is the one the template's Playwright wants.
RUN cd /tmp && npx --yes playwright@1.66.1 install --with-deps --only-shell chromium && rm -rf /root/.npm /var/lib/apt/lists/* && chmod -R a+rX /opt/browsers
# acorn reads a built script for page-script.mjs, the same version as in web/package.json.
# playwright-core opens the one page for open-page.mjs, the version of the browser above.
# Petal is what a planning step reads for its mockups, at the version a new product starts with.
RUN npm install --prefix /opt/mandalia --no-audit --no-fund acorn@8.19.2 playwright-core@1.66.1 \
 "$(node -p 'require("/opt/mandalia/template/package.json").dependencies.petal')" && rm -rf /root/.npm
COPY images/step/check.mjs images/step/finder.mjs images/step/scripted.mjs images/step/scripted-words.mjs images/step/scripted-wrangler.mjs images/step/one-page.mjs images/step/page-script.mjs images/step/open-page.mjs images/step/scripted-artifact.mjs images/step/scripted-gh.mjs images/step/scripted-tailscale.mjs images/step/secrets.mjs images/step/scan.mjs images/step/pack.mjs images/step/publish.mjs images/step/measure.mjs /opt/mandalia/
RUN git config --system user.name Claude && git config --system user.email claude@localhost && git config --system safe.directory '*' && mkdir -p /cache /claude && chown 1000:1000 /cache /claude
USER 1000
