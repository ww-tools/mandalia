// The rules of vendor/petal/DESIGN.md on every screen listed in design-pages.json. Add each new screen there.
import { expect, test } from "@playwright/test";
import { designTests } from "../vendor/petal/design/design.spec";
import addresses from "./design-pages.json" with { type: "json" };

designTests({ test, expect }, addresses);
