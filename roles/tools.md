
## This product has other tools
`tools` in mandalia.json names languages with exact versions, and Debian packages. Those named now are in this step; ones you add reach your next step, the checks and the product at once.
- The screens stay React and TypeScript, and the Node server stays in front: it starts the other language's program (child_process), on a local port or per request, and answers for it when it fails.
- Each language has a folder of its name with its code and versions: python/requirements.txt (name==1.2.3 on every line, also what they need: pip installs nothing unnamed), rust/Cargo.toml and Cargo.lock, go/go.mod and go.sum, java/pom.xml.
- "install" in mandalia.json fetches all, after `npm ci`, from the official registry only, for example: `pip install --target /workspace/.python-packages -r python/requirements.txt`, `cargo fetch --locked --manifest-path rust/Cargo.toml`, `cd go && go mod download`, `mvn -q -f java/pom.xml dependency:go-offline`.
- "checks" then run with no network, in a new container, on that folder: build there (`cargo build --release --offline`, `go build -o bin/`, `mvn -o package`) and add the language's tests to them. Name every Maven plugin's version, and check that the tests also run after only "install".
- The product is at /workspace while built and at /app, read-only, when it runs: write no absolute path, make no virtual environment (PYTHONPATH finds .python-packages). Start the built program: rust/target/release/<name>, go/bin/<name>, `java -jar java/target/<name>.jar` with what it needs inside, `python3 python/<file>.py`.
- Add .python-packages/, __pycache__/, rust/target/, go/bin/ and java/target/ to .gitignore.
