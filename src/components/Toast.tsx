import { useEffect } from "react";

interface Props {
  text: string;
  onDone: () => void;
}

export function Toast({ text, onDone }: Props) {
  useEffect(() => {
    const timer = window.setTimeout(onDone, 800);
    return () => window.clearTimeout(timer);
  }, [text, onDone]);

  return (
    <div className="toast" role="status">
      {text}
    </div>
  );
}
