import { useState } from "react";

import { Button, type ButtonProps } from "./Button";
import { Modal } from "./Modal";

/**
 * A button whose action can't be undone. With a caution from the core, it
 * asks first, saying what taking it does; without one, it acts at once.
 */
export function CautionButton({
  caution,
  children,
  onClick,
  ...props
}: ButtonProps & { caution: string | null; children: string }) {
  const [confirming, setConfirming] = useState(false);
  return (
    <>
      <Button
        {...props}
        onClick={() => {
          if (caution === null) onClick?.();
          else setConfirming(true);
        }}
      >
        {children}
      </Button>
      {confirming && caution !== null && (
        <Modal
          open
          title={`${children}?`}
          onClose={() => {
            setConfirming(false);
          }}
          footer={
            <>
              <Button
                onClick={() => {
                  setConfirming(false);
                }}
              >
                Cancel
              </Button>
              <Button
                variant="solid"
                className="button-primary"
                onClick={() => {
                  setConfirming(false);
                  onClick?.();
                }}
              >
                {children}
              </Button>
            </>
          }
        >
          <p className="code-head-meta">{caution}</p>
        </Modal>
      )}
    </>
  );
}
