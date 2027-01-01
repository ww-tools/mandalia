// The rules of Petal's DESIGN.md (node_modules/petal) on every screen listed in design-pages.json. Add each new screen there.
import { expect, test } from "@playwright/test";
import { designTests } from "petal/design";
import addresses from "./design-pages.json" with { type: "json" };

designTests({ test, expect }, addresses);
