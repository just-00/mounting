import ReactMarkdown from "react-markdown";
import { useEffect, useState } from "react";
import { api } from "../api";
import type { NoteRecord } from "../types";

interface Props {
  entityType: "spot" | "route";
  entityId: string;
}

export function NotesPanel({ entityType, entityId }: Props) {
  const [notes, setNotes] = useState<NoteRecord[]>([]);
  const [content, setContent] = useState("");

  const load = async () => {
    const data = await api.getNotes(entityType, entityId);
    setNotes(data);
  };

  useEffect(() => {
    load().catch(console.error);
  }, [entityType, entityId]);

  const submit = async () => {
    if (!content.trim()) return;
    await api.addNote(entityType, entityId, content.trim());
    setContent("");
    await load();
  };

  return (
    <div style={{ marginTop: 16 }}>
      <h4>备注</h4>
      <textarea
        rows={4}
        value={content}
        onChange={(e) => setContent(e.target.value)}
        placeholder="支持 Markdown"
        style={{ width: "100%" }}
      />
      <div style={{ marginTop: 8 }}>
        <button className="btn btn-primary" onClick={submit}>
          添加备注
        </button>
      </div>
      <div style={{ marginTop: 16 }}>
        {notes.map((note) => (
          <div key={note.id} className="note-item">
            <time>{new Date(note.created_at).toLocaleString()}</time>
            <ReactMarkdown>{note.content}</ReactMarkdown>
          </div>
        ))}
      </div>
    </div>
  );
}
