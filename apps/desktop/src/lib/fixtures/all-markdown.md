# Heading 1
## Heading 2
### Heading 3
#### Heading 4
##### Heading 5
###### Heading 6

---

## Text Formatting

Regular paragraph text with **bold**, *italic*, and ***bold italic*** formatting.

You can also use ~~strikethrough~~ and `inline code`.

Here's a [link to Google](https://google.com).

Here's some text with a footnote.[^1]

> This is a blockquote.
>
> It can span multiple lines and contain **formatted text**.

---

## Lists

### Unordered List

- First item
- Second item
  - Nested item
  - Another nested item
- Third item

### Ordered List

1. First step
2. Second step
3. Third step
   1. Nested step
   2. Another nested step

### Task List

- [x] Completed task
- [ ] Incomplete task
- [ ] Another task

---

## Code

Inline code: `const greeting = "Hello World";`

### JavaScript Code Block

```javascript
function greet(name) {
  return `Hello, ${name}!`;
}

console.log(greet("World"));
```

### React / JSX

```tsx
import React from "react";

export function Button({ children, onClick }) {
  return (
    <button onClick={onClick}>
      {children}
    </button>
  );
}
```

---

## Tables

| Name | Role | Status |
|------|------|--------|
| Alice | Designer | Active |
| Bob | Engineer | Pending |
| Charlie | Product Manager | Inactive |

### Alignment

| Left | Center | Right |
|:-----|:------:|------:|
| Text | Text | 100 |
| Text | Text | 200 |
| Text | Text | 300 |

---

## Images

![Example Image](https://placehold.co/600x300)

---

## Links

[Regular Link](https://example.com)

<https://example.com>

[Email Link](mailto:hello@example.com)

---

## Horizontal Rules

Three dashes:

---

Three asterisks:

***

---

## Nested Blockquotes

> Level one
>
> > Level two
> >
> > > Level three

---

## Escaping Characters

\*This text is not italic\*

\# This is not a heading

\`This is not code\`

---

## Extended Markdown (GitHub Flavored)

### Collapsible Section

<details>
<summary>Click to expand</summary>

This content is hidden until expanded.

- Hidden item one
- Hidden item two

</details>

### Footnotes

This sentence has a footnote.[^2]

[^1]: This is the first footnote.
[^2]: This is another footnote with additional information.

### Emoji

:smile: :rocket: :wave: :fire:

### Math (Supported by Some Renderers)

Inline math: $E = mc^2$

Block math:

$$
f(x) = \frac{x^2 + 1}{2x}
$$

---

## Final Section

**That's it!** This document covers:

- Headings
- Paragraphs
- Text formatting
- Links
- Images
- Lists
- Checkboxes
- Tables
- Code blocks
- Blockquotes
- Horizontal rules
- Nested elements
- Footnotes
- HTML elements
- Math expressions
- Emoji
