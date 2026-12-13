import type { HTMLAttributes, ReactNode } from "react";

interface DescriptionListItem {
  term: ReactNode;
  value: ReactNode;
}

interface DescriptionListProps extends HTMLAttributes<HTMLDListElement> {
  items?: readonly DescriptionListItem[];
  density?: "standard" | "compact";
  /** `adaptive` is a grid when its container (the nearest `@container`) is at
   *  least 280px wide, and stacks each term over its value when narrower. */
  layout?: "grid" | "adaptive";
  children?: ReactNode;
}

/** A list of terms and values with shared spacing and icon treatment. */
export function DescriptionList({
  items,
  density = "standard",
  layout = "grid",
  children,
  className,
  ...rest
}: DescriptionListProps) {
  return (
    <dl
      {...rest}
      className={[
        "m-0 grid [&_dt]:text-[var(--text-muted)] [&_dd]:m-0 [&_dd]:flex [&_dd]:min-w-0 [&_dd]:items-center [&_dd]:gap-1.5 [&_dd]:[overflow-wrap:anywhere] [&_dd_svg]:size-[13px] [&_dd_svg]:shrink-0 [&_dd_svg]:text-[var(--text-muted)]",
        layout === "grid"
          ? "grid-cols-[max-content_1fr]"
          : "grid-cols-1 [&_dd]:pb-2 @min-[280px]:grid-cols-[minmax(92px,max-content)_minmax(0,1fr)] @min-[280px]:items-center @min-[280px]:[&_dd]:min-h-7 @min-[280px]:[&_dd]:pb-0",
        layout === "adaptive"
          ? "gap-x-4 gap-y-0.5"
          : density === "compact"
            ? "gap-x-4 gap-y-1"
            : "gap-x-5 gap-y-1.5",
        className ?? "",
      ].join(" ")}
    >
      {items?.map(({ term, value }, index) => (
        <div key={index} className="contents">
          <dt>{term}</dt>
          <dd>{value}</dd>
        </div>
      ))}
      {children}
    </dl>
  );
}
