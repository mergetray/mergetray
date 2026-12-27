import js from "@eslint/js";
import reactHooks from "eslint-plugin-react-hooks";
import globals from "globals";
import tseslint from "typescript-eslint";

const dialogSelector = /\[\s*(?:role\s*=\s*["']?dialog|aria-modal\s*=\s*["']?true)["']?\s*\]/i;
const dialogSelectorMessage = "Use the shared dialog helpers in lib/keyboardTargets.";

const rawColorInClass =
  /(?:^|[\s:])(?:text|bg|border(?:-[trblxy])?|ring(?:-offset)?|outline|fill|stroke|accent|caret|decoration|divide|placeholder|from|via|to|shadow)-\[[^\]]*(?:#[0-9a-fA-F]{3,8}\b|(?:rgba?|hsla?|light-dark)\()/;
const rawColorLiteral = /(?:^|[\s,(])(?:#[0-9a-fA-F]{3,8}\b|(?:rgba?|hsla?|light-dark)\()/;
const colorStyleProperties = new Set([
  "color",
  "background",
  "backgroundColor",
  "border",
  "borderColor",
  "borderTopColor",
  "borderBottomColor",
  "borderLeftColor",
  "borderRightColor",
  "outlineColor",
  "boxShadow",
  "fill",
  "stroke",
]);
const tailwindVariant =
  "(?:(?:hover|focus|focus-visible|focus-within|active|disabled|first|last|odd|even|before|after|placeholder|selection|dark|sm|md|lg|xl|2xl|open|checked|invalid|required|read-only|motion-safe|motion-reduce|(?:group|peer|data|not|aria|has)-[a-z0-9[\\]-]+|\\[[^\\s\\]]+\\]):)";
const tailwindHyphenPrefix =
  "(?:text|bg|border|font|ring|outline|p|px|py|pt|pb|pl|pr|m|mx|my|mt|mb|ml|mr|w|h|min-w|max-w|min-h|max-h|flex|grid|gap|rounded|shadow|opacity|z|leading|tracking|whitespace|cursor|overflow|select|pointer-events|items|justify|self|content|place|col|row|inset|top|right|bottom|left|size|shrink|grow|basis|order|inline)";
const tailwindStandaloneUtility =
  "(?:hidden|block|flex|grid|inline|inline-flex|inline-block|truncate)";
const tailwindImportantToken = new RegExp(
  `(?:^|\\s)(?:${tailwindVariant}+[a-z0-9[\\]().,/_%-]+!|${tailwindHyphenPrefix}-[a-z0-9[\\]().,/_%-]+!|${tailwindVariant}*!(?:${tailwindHyphenPrefix}-[a-z0-9[\\]().,/_%-]+|${tailwindStandaloneUtility}))(?=\\s|$)`,
);
const tailwindBareImportantToken = new RegExp(`(?:^|\\s)${tailwindStandaloneUtility}!(?=\\s|$)`);

/** Collect string values inside an expression (literals, template quasis, ternaries, arrays, join). */
function stringValues(node, out = []) {
  if (!node) return out;
  if (node.type === "Literal" && typeof node.value === "string") {
    out.push({ node, value: node.value });
  } else if (node.type === "TemplateLiteral") {
    for (const quasi of node.quasis) {
      if (typeof quasi.value.cooked === "string") {
        out.push({ node: quasi, value: quasi.value.cooked });
      }
    }
    for (const expr of node.expressions) stringValues(expr, out);
  } else if (node.type === "JSXExpressionContainer") {
    stringValues(node.expression, out);
  } else if (node.type === "ConditionalExpression") {
    stringValues(node.consequent, out);
    stringValues(node.alternate, out);
  } else if (node.type === "LogicalExpression") {
    stringValues(node.left, out);
    stringValues(node.right, out);
  } else if (node.type === "ArrayExpression") {
    for (const el of node.elements) stringValues(el, out);
  } else if (node.type === "CallExpression") {
    stringValues(node.callee, out);
    for (const arg of node.arguments) stringValues(arg, out);
  } else if (node.type === "MemberExpression") {
    stringValues(node.object, out);
  }
  return out;
}

const noRawColorRule = {
  create(context) {
    const message = "Use a CSS design token (var(--...)) instead of a raw color literal.";
    const check = (node, value, pattern) => {
      if (pattern.test(value)) context.report({ node, message });
    };
    return {
      Literal(node) {
        if (typeof node.value === "string") check(node, node.value, rawColorInClass);
      },
      TemplateElement(node) {
        if (typeof node.value.cooked === "string") check(node, node.value.cooked, rawColorInClass);
      },
      JSXAttribute(attr) {
        if (attr.name.type !== "JSXIdentifier" || !attr.value) return;
        const name = attr.name.name;
        if (name === "fill" || name === "stroke") {
          for (const entry of stringValues(attr.value)) {
            check(entry.node, entry.value, rawColorLiteral);
          }
        } else if (
          name === "style" &&
          attr.value.type === "JSXExpressionContainer" &&
          attr.value.expression.type === "ObjectExpression"
        ) {
          for (const prop of attr.value.expression.properties) {
            if (prop.type !== "Property" || prop.computed) continue;
            const key =
              prop.key.type === "Identifier"
                ? prop.key.name
                : prop.key.type === "Literal" && typeof prop.key.value === "string"
                  ? prop.key.value
                  : null;
            if (key && colorStyleProperties.has(key)) {
              for (const entry of stringValues(prop.value)) {
                check(entry.node, entry.value, rawColorLiteral);
              }
            }
          }
        }
      },
    };
  },
};

const noTailwindImportantRule = {
  create(context) {
    const message =
      "Avoid Tailwind `!` important modifiers; fix specificity or CSS cascade layers instead.";
    const reported = new WeakSet();
    const check = (node, value, pattern) => {
      if (!reported.has(node) && pattern.test(value)) {
        reported.add(node);
        context.report({ node, message });
      }
    };
    return {
      Literal(node) {
        if (typeof node.value === "string") check(node, node.value, tailwindImportantToken);
      },
      TemplateElement(node) {
        if (typeof node.value.cooked === "string") {
          check(node, node.value.cooked, tailwindImportantToken);
        }
      },
      JSXAttribute(attr) {
        if (attr.name.type !== "JSXIdentifier" || attr.name.name !== "className" || !attr.value) {
          return;
        }
        for (const entry of stringValues(attr.value)) {
          check(entry.node, entry.value, tailwindBareImportantToken);
        }
      },
    };
  },
};

/** Build a small AST-selector rule so independent conventions never clobber each other in flat config. */
function selectorRule(entries) {
  return {
    create(context) {
      return Object.fromEntries(
        entries.map(({ selector, message }) => [
          selector,
          (node) => {
            context.report({ node, message });
          },
        ]),
      );
    },
  };
}

const mergetrayPlugin = {
  rules: {
    "no-dialog-selector": selectorRule([
      { selector: `Literal[value=${dialogSelector}]`, message: dialogSelectorMessage },
      {
        selector: `TemplateElement[value.cooked=${dialogSelector}]`,
        message: dialogSelectorMessage,
      },
    ]),
    "no-raw-form-controls": selectorRule([
      {
        selector:
          "JSXOpeningElement[name.type='JSXIdentifier'][name.name=/^(input|textarea|select)$/]",
        message:
          "Use a shared form primitive (TextInput, TextArea, Select, Slider, Checkbox, or RadioGroup).",
      },
    ]),
    "no-inline-svg": selectorRule([
      {
        selector: "JSXOpeningElement[name.name='svg']",
        message: "Use a shared icon from Icons.tsx.",
      },
    ]),
    "no-hardcoded-provider": selectorRule([
      {
        selector:
          "Property[value.type='Literal'][value.value=/^(Start )?(Codex|Claude(?: Code)?|Pi|Antigravity)$/]",
        message: "Use the name or options from the session provider registry.",
      },
      {
        selector:
          "Property:matches([key.value=/^(Codex|Claude(?: Code)?|Pi|Antigravity)$/], [key.name=/^(Codex|Claude|Pi|Antigravity)$/])",
        message: "Use the session provider registry for display metadata.",
      },
      {
        selector:
          "ArrayExpression:has(> Literal[value='codex']):has(> Literal[value='claude_code'])",
        message: "Derive provider options from the session provider registry.",
      },
    ]),
    "no-headless-button": selectorRule([
      {
        selector:
          "ImportDeclaration[source.value='@headlessui/react'] > ImportSpecifier[imported.name='Button']",
        message: "Use Button or IconButton from src/components/.",
      },
    ]),
    "no-raw-color": noRawColorRule,
    "no-tailwind-important": noTailwindImportantRule,
  },
};

export default tseslint.config(
  { ignores: ["dist", "public", "src-tauri", "src/bindings"] },
  js.configs.recommended,
  ...tseslint.configs.strictTypeChecked,
  ...tseslint.configs.stylisticTypeChecked,
  {
    languageOptions: {
      globals: globals.browser,
      parserOptions: { projectService: true, tsconfigRootDir: import.meta.dirname },
    },
    plugins: { "react-hooks": reactHooks, mergetray: mergetrayPlugin },
    rules: {
      ...reactHooks.configs.recommended.rules,
      // No escape hatches from the type system.
      "@typescript-eslint/no-explicit-any": "error",
      "@typescript-eslint/no-non-null-assertion": "error",
      "@typescript-eslint/ban-ts-comment": [
        "error",
        { "ts-expect-error": "allow-with-description" },
      ],
      "@typescript-eslint/consistent-type-assertions": ["error", { assertionStyle: "never" }],
      "@typescript-eslint/switch-exhaustiveness-check": "error",
      "@typescript-eslint/restrict-template-expressions": ["error", { allowNumber: true }],
    },
    linterOptions: { reportUnusedDisableDirectives: "error" },
  },
  // Backend queries and dispatch live in src/api/queries.ts, so every query
  // shares queryKeys and every action gets feedback, optimism, and refresh.
  {
    files: ["src/**/*.{ts,tsx}"],
    ignores: ["src/api/queries.ts", "**/*.{test,spec}.{ts,tsx}", "**/__tests__/**"],
    rules: {
      "@typescript-eslint/no-restricted-imports": [
        "error",
        {
          paths: [
            {
              name: "@tanstack/react-query",
              importNames: [
                "infiniteQueryOptions",
                "queryOptions",
                "useInfiniteQuery",
                "usePrefetchInfiniteQuery",
                "usePrefetchQuery",
                "useQueries",
                "useQuery",
                "useSuspenseInfiniteQuery",
                "useSuspenseQueries",
                "useSuspenseQuery",
              ],
              message: "Define backend queries in src/api/queries.ts.",
            },
          ],
        },
      ],
      "no-restricted-properties": [
        "error",
        {
          object: "backend",
          property: "dispatch",
          message: "Dispatch actions with useDispatch from src/api/queries.ts.",
        },
      ],
    },
  },
  // Dialog DOM queries go through lib/keyboardTargets.ts.
  {
    files: ["src/**/*.{ts,tsx}"],
    ignores: ["src/lib/keyboardTargets.ts"],
    rules: {
      "mergetray/no-dialog-selector": "error",
    },
  },
  // Form controls come from the shared primitives, so focus rings, disabled
  // styling, and dropdown behavior stay the same everywhere.
  {
    files: ["src/**/*.{jsx,tsx}"],
    ignores: ["src/components/{TextInput,TextArea,Select,Checkbox}.tsx"],
    rules: {
      "mergetray/no-raw-form-controls": "error",
    },
  },
  {
    files: ["src/**/*.{ts,tsx}"],
    ignores: [
      "src/components/{TextInput,TextArea,Select,Checkbox,Slider,RadioGroup,SegmentedControl}.tsx",
      // The environment picker is a menu styled like PickerMenu, not a form field.
      "src/components/StreamFooter.tsx",
      // So is the session picker: it switches what the panel shows, with commands below.
      "src/components/SessionPicker.tsx",
    ],
    rules: {
      "no-restricted-imports": [
        "error",
        {
          paths: [
            {
              name: "@headlessui/react",
              importNames: [
                "Input",
                "Textarea",
                "Select",
                "Checkbox",
                "Radio",
                "RadioGroup",
                "Listbox",
              ],
              message:
                "Use a shared form primitive (TextInput, TextArea, Select, Slider, Checkbox, RadioGroup, or SegmentedControl).",
            },
          ],
        },
      ],
    },
  },
  // Icons live in Icons.tsx (except animated/indicator primitives and the chart plot).
  {
    files: ["src/**/*.{jsx,tsx}"],
    ignores: ["src/components/{Icons,Spinner,StatusDot,Checkbox,TimeSeriesChart}.tsx"],
    rules: {
      "mergetray/no-inline-svg": "error",
    },
  },
  // Buttons go through Button or IconButton so sizing, focus rings, and variants stay consistent.
  {
    files: ["src/**/*.{ts,tsx}"],
    ignores: ["src/components/{Button,IconButton}.tsx"],
    rules: {
      "mergetray/no-headless-button": "error",
    },
  },
  // Colors in components come from CSS design tokens so light, dark, and red-green themes stay in sync.
  {
    files: ["src/**/*.{ts,tsx}"],
    ignores: ["src/components/{Icons,TerminalView}.tsx", "src/**/*.{test,spec}.{ts,tsx}"],
    rules: {
      "mergetray/no-raw-color": "error",
    },
  },
  // Keep Tailwind specificity clean instead of using `!` overrides to fight unlayered CSS.
  {
    files: ["src/**/*.{ts,tsx}"],
    ignores: ["src/**/*.{test,spec}.{ts,tsx}"],
    rules: {
      "mergetray/no-tailwind-important": "error",
    },
  },
  // Session provider metadata lives in lib/sessionProviders.ts.
  {
    files: ["src/**/*.{ts,tsx}"],
    ignores: ["src/lib/sessionProviders.ts", "src/**/*.{test,spec}.{ts,tsx}"],
    rules: {
      "mergetray/no-hardcoded-provider": "error",
    },
  },
  // Browser storage goes through lib/storage.ts so unavailable storage fails safely.
  {
    files: ["src/**/*.{js,jsx,ts,tsx}"],
    ignores: ["src/lib/storage.ts", "src/**/*.{test,spec}.{js,jsx,ts,tsx}"],
    rules: {
      "no-restricted-globals": [
        "error",
        {
          globals: [
            { name: "localStorage", message: "Use readStored or writeStored from lib/storage.ts." },
          ],
          checkGlobalObject: true,
        },
      ],
    },
  },
  { files: ["eslint.config.js"], ...tseslint.configs.disableTypeChecked },
);
