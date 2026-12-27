import { useState } from "react";
import { Button } from "./Button";

/** Something that cannot be taken back asks once more, in the same place. */
export function Confirm({ name, sure, onYes }: { name: string; sure: string; onYes: () => unknown }) {
  const [asking, setAsking] = useState(false);
  if (!asking) return <Button onPress={() => setAsking(true)}>{name}</Button>;
  return (
    <span className="across">
      <Button
        kind="main"
        onPress={async () => {
          await onYes();
          setAsking(false);
        }}
      >
        {sure}
      </Button>
      <Button onPress={() => setAsking(false)}>No, keep it</Button>
    </span>
  );
}
