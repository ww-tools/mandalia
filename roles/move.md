
## This ticket moves the product from its copy of {{library}} to the package
{{library}} is now given out as a package. This product still holds a copy in vendor/{{slug}}, which is why the check did not pass. Use version {{number}} of the package instead, at exactly this address:
    {{address}}
1. `npm install --save-exact {{address}}`, in the folder with the package.json that uses it.
2. When the package brings a `{{slug}}-move`, run it from the product's root: `npx {{slug}}-move file:moving`, then step 1 again, which puts the address back. It does most of the move and lists what is left.
3. Do the rest: import it by its name, remove vendor/{{slug}} and its name under "libraries" in mandalia.json, and `npm install` once more.
Never copy the package into the product and never change it. Change nothing that the move does not call for.
