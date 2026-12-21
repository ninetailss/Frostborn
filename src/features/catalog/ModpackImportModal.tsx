import { useEffect, useState } from "react";
import { FileArchive, Info } from "lucide-react";

import { Button } from "../../components/ui/Button";
import { Field, Input } from "../../components/ui/Form";
import { Modal } from "../../components/ui/Modal";
import { TaskProgressView } from "../../components/ui/TaskProgressView";
import { useTaskProgress } from "../../context/TaskProgressContext";
import { api, toAppError } from "../../lib/ipc";
import type { InstanceDetail } from "../../lib/types";

export interface ModpackImportModalProps {
  filePath: string;
  onClose: () => void;
  onImported: (instance: InstanceDetail) => void;
}

export function ModpackImportModal({ filePath, onClose, onImported }: ModpackImportModalProps) {
  const { tasks } = useTaskProgress();
  const [nameOverride, setNameOverride] = useState("");
  const [submitting, setSubmitting] = useState(false);
  const [taskId, setTaskId] = useState<string | null>(null);
  const [cancelling, setCancelling] = useState(false);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    setNameOverride("");
    setSubmitting(false);
    setTaskId(null);
    setCancelling(false);
    setError(null);
  }, [filePath]);

  const progress = taskId ? tasks[taskId] : undefined;
  const isCurseforgeZip = filePath.toLowerCase().endsWith(".zip");

  const handleClose = () => {
    if (!submitting) onClose();
  };

  const handleImport = async () => {
    if (submitting) return;
    const trimmed = nameOverride.trim();
    if (Array.from(trimmed).length > 48) {
      setError("Название сборки должно быть не длиннее 48 символов.");
      return;
    }
    const nextTaskId = crypto.randomUUID();
    setSubmitting(true);
    setTaskId(nextTaskId);
    setCancelling(false);
    setError(null);
    try {
      const created = await api.catalogImportModpack(
        filePath,
        trimmed.length > 0 ? trimmed : null,
        nextTaskId,
      );
      onImported(created);
    } catch (reason) {
      const appError = toAppError(reason);
      if (appError.code === "TASK_CANCELLED") {
        setError("Импорт отменён. Сборка не создана.");
      } else {
        setError(
          appError.details ? `${appError.message} (${appError.details})` : appError.message,
        );
      }
    } finally {
      setSubmitting(false);
      setTaskId(null);
      setCancelling(false);
    }
  };

  const cancelImport = async () => {
    if (!taskId || cancelling) return;
    setCancelling(true);
    try {
      await api.cancelTask(taskId);
    } catch {
      setCancelling(false);
    }
  };

  return (
    <Modal
      open
      onClose={handleClose}
      title="Импорт модпака"
      description={`Будет создана новая сборка из файла модпака. Загрузчик и файлы игры установятся автоматически.`}
      size="md"
      closeOnOverlay={!submitting}
      hideCloseButton={submitting}
      footer={
        <>
          <Button variant="secondary" onClick={handleClose} disabled={submitting}>
            Отмена
          </Button>
          <Button
            variant="primary"
            icon={FileArchive}
            loading={submitting}
            disabled={submitting}
            onClick={() => void handleImport()}
          >
            Импортировать
          </Button>
        </>
      }
    >
      <div className="space-y-4">
        <div className="rounded-xl border border-slate-800/80 bg-frost-bg/35 px-4 py-3">
          <div className="text-xs font-medium text-frost-muted">Файл модпака</div>
          <div className="mt-1 break-all font-mono text-xs leading-relaxed text-frost-muted">
            {filePath}
          </div>
        </div>

        <Field
          label="Название сборки (необязательно)"
          htmlFor="modpack-name-override"
          hint="Если оставить пустым, возьмётся название из модпака. До 48 символов."
        >
          <Input
            id="modpack-name-override"
            name="modpack-name"
            value={nameOverride}
            onChange={(event) => {
              setNameOverride(event.target.value);
              if (error) setError(null);
            }}
            placeholder="Например, Мой модпак"
            maxLength={48}
            autoComplete="off"
            disabled={submitting}
          />
        </Field>

        <div className="flex items-start gap-2 rounded-xl border border-sky-400/20 bg-sky-400/[0.05] px-4 py-3 text-xs leading-relaxed text-frost-muted">
          <Info className="mt-0.5 h-4 w-4 shrink-0 text-sky-300" strokeWidth={1.9} aria-hidden="true" />
          <span>
            Поддерживаются файлы{" "}
            <code className="font-mono text-frost-muted">.mrpack</code> (Modrinth) и{" "}
            <code className="font-mono text-frost-muted">.zip</code> (CurseForge).
            {isCurseforgeZip
              ? " Для модпаков CurseForge нужен API-ключ в «Общих настройках»."
              : ""}
          </span>
        </div>

        {progress && submitting ? (
          <TaskProgressView task={progress} onCancel={cancelImport} cancelling={cancelling} />
        ) : null}

        {error ? (
          <div
            role="alert"
            className="rounded-xl border border-frost-danger/25 bg-frost-danger/[0.06] px-4 py-3 text-sm leading-relaxed text-frost-danger"
          >
            {error}
          </div>
        ) : null}
      </div>
    </Modal>
  );
}
