
## Libraries
Source that other products build in, not a running product being asked. The released ones are in /in/libraries/<name>, when there are any.
- One listed below as a package is used as a package: `npm install --save-exact <its address>` and import it by its name, from node_modules/. Never copy it into the product, and mandalia.json does not name it.
- To use any other, copy it unchanged to vendor/<name> (`cp -r /in/libraries/<name> vendor/<name>`), name it in mandalia.json as "libraries": ["<name>"] and import it by its path. No npm package.
- Never edit vendor/ or node_modules/: the checks refuse a copy that is no released version.
- A product becomes a library with "shares": "<folder>" in mandalia.json: that folder is what others get.
