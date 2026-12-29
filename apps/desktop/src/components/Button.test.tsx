// @vitest-environment happy-dom
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";
import { Button, type ButtonVariant } from "./Button";

describe("Button", () => {
  it("uses a pointer cursor only for link buttons", () => {
    const linkHtml = renderToStaticMarkup(<Button variant="link">#278</Button>);
    expect(linkHtml).toContain("cursor-pointer");
    expect(linkHtml).toContain("disabled:cursor-default");

    const chromeVariants: ButtonVariant[] = ["solid", "outline", "ghost"];
    for (const variant of chromeVariants) {
      const html = renderToStaticMarkup(<Button variant={variant}>Save</Button>);
      expect(html).not.toContain("cursor-pointer");
    }
  });
});
