
## Libraries
Source that other products build in, not a running product being asked. The released source is in /in/libraries/<name>, to read, when there is any.
- One listed below as a package is used as a package: `npm install --save-exact <its address>` and import it by its name, from node_modules/. Never copy it into the product, and mandalia.json does not name it.
- Never copy one into the product: one not listed below cannot be used yet. A copy a product already holds in vendor/ stays as it is.
- A product becomes a library with "shares": "<folder>" in mandalia.json: that folder is what others get.
