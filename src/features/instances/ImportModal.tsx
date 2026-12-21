import { useEffect, useState } from "react";
import {
  AlertTriangle,
  CheckCircle2,
  Download,
  FolderInput,
  Layers,
  Loader2,
  RefreshCw,
} from "lucide-react";

import { Button } from "../../components/ui/Button";
import { Badge } from "../../components/ui/Feedback";
import { Field, Input } from "../../components/ui/Form";
import { Modal } from "../../components/ui/Modal";
import { TaskProgressView } from "../../components/ui/TaskProgressView";
import { useTaskProgress } from "../../context/TaskProgressContext";
import { useResource } from "../../hooks/useResource";
import { formatBytes, loaderLabel } from "../../lib/format";
import { api, toAppError } from "../../lib/ipc";
import type { InstanceDetail } from "../../lib/types";

export interface ImportModalProps {
  path: string;
  onClose: () => void;
  onImported: (instance: InstanceDetail) => void;
}

export function ImportModal({ path, onClose, onImported }: ImportModalProps) {
  const { tasks } = useTaskProgress();
  const previewResource = useResource(() => api.previewImport(path), [path]);
  const [nameOverride, setNameOverride] = useState("");
  const [submitting, setSubmitting] = useState(false);
  const [taskId, setTaskId] = useState<string | null>(null);
  const [cancelling, setCancelling] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const cancelImport = async () => {
    if (!taskId || cancelling) return;
    setCancelling(true);
    try {
      await api.cancelTask(taskId);
    } catch {
      setCancelling(false);
    }
  };

  useEffect(() => {
    setNameOverride(previewResource.data?.name ?? "");
    setError(null);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [previewResource.data]);

  const progress = taskId ? tasks[taskId] : undefined;
  const preview = previewResource.data;

  const handleClose = () => {
    if (!submitting) onClose();
  };

  const handleImport = async () => {
    if (!preview || submitting) return;
    const trimmed = nameOverride.trim();
    if (!trimmed) {
      setError("Введите название новой сборки.");
      return;
    }
    if (Array.from(trimmed).length > 48) {
      setError("Название сборки должно быть не длиннее 48 символов.");
      return;
    }
    const nextTaskId = crypto.randomUUID();
    setSubmitting(true);
    setTaskId(nextTaskId);
    setError(null);
    try {
      const created = await api.importInstance(path, trimmed, nextTaskId);
      onImported(created);
    } catch (reason) {
      const appError = toAppError(reason);
      setError(
        appError.details ? `${appError.message} (${appError.details})` : appError.message,
      );
    } finally {
      setSubmitting(false);
      setTaskId(null);
      setCancelling(false);
    }
  };

  const categories = preview?.contentSummary.categories ?? [];
  const totalFiles = categories.reduce((sum, item) => sum + item.files, 0);
  const totalBytes = categories.reduce((sum, item) => sum + item.bytes, 0);

  return (
    <Modal
      open
      onClose={handleClose}
      title="Импорт сборки"
      description="Проверьте параметры. Исходная папка не изменится."
      size="lg"
      closeOnOverlay={!submitting}
      hideCloseButton={submitting}
      footer={
        <>
          <Button variant="secondary" onClick={handleClose} disabled={submitting}>
            Отмена
          </Button>
          <Button
            variant="primary"
            icon={Download}
            loading={submitting}
            disabled={!preview || submitting || nameOverride.trim().length === 0}
            onClick={() => void handleImport()}
          >
            Импортировать сборку
          </Button>
        </>
      }
    >
      <div className="space-y-4">
        <div className="flex items-start gap-3 rounded-xl border border-slate-800/80 bg-frost-bg/35 px-4 py-3">
          <FolderInput className="mt-0.5 h-4 w-4 shrink-0 text-sky-300" strokeWidth={1.9} aria-hidden="true" />
          <div className="min-w-0">
            <div className="text-xs font-medium text-frost-muted">Выбранная папка</div>
            <div className="mt-0.5 break-all font-mono text-xs leading-relaxed text-frost-muted">
              {path}
            </div>
          </div>
        </div>

        {previewResource.loading && !preview ? (
          <div className="flex items-center gap-2 rounded-xl border border-slate-800/80 bg-frost-bg/40 px-4 py-6 text-sm text-frost-muted">
            <Loader2 className="h-4 w-4 animate-spin text-sky-300" aria-hidden="true" />
            Определяем формат сборки…
          </div>
        ) : previewResource.error && !preview ? (
          <div className="space-y-3 rounded-xl border border-frost-danger/25 bg-frost-danger/[0.06] px-4 py-4">
            <div className="flex items-start gap-2 text-sm leading-relaxed text-frost-danger">
              <AlertTriangle className="mt-0.5 h-4 w-4 shrink-0" strokeWidth={1.9} aria-hidden="true" />
              <div>
                <div className="font-medium">Не удалось распознать сборку</div>
                <p className="mt-1 text-xs leading-relaxed">
                  {previewResource.error.message}
                  {previewResource.error.details ? ` (${previewResource.error.details})` : ""}
                </p>
              </div>
            </div>
            <Button variant="secondary" size="sm" icon={RefreshCw} onClick={previewResource.reload}>
              Повторить проверку
            </Button>
          </div>
        ) : preview ? (
          <>
            <div className="flex flex-wrap items-center gap-2">
              <Badge tone="accent">{preview.sourceLabel}</Badge>
              <Badge tone="accent">Minecraft {preview.minecraftVersion}</Badge>
              <Badge
                tone={preview.loaderKind === "vanilla" ? "neutral" : "success"}
                icon={preview.loaderKind === "vanilla" ? undefined : Layers}
              >
                {loaderLabel(preview.loaderKind)}
                {preview.loaderVersion ? ` ${preview.loaderVersion}` : ""}
              </Badge>
              {preview.loaderKind !== "vanilla" && !preview.loaderVersion ? (
                <Badge tone="warning">Версия загрузчика не указана — будет выбрана последняя</Badge>
              ) : null}
            </div>

            <Field
              label="Название сборки"
              htmlFor="import-instance-name"
              hint="До 48 символов. Можно изменить перед импортом."
            >
              <Input
                id="import-instance-name"
                value={nameOverride}
                onChange={(event) => {
                  setNameOverride(event.target.value);
                  if (error) setError(null);
                }}
                maxLength={48}
                autoComplete="off"
                disabled={submitting}
                invalid={Boolean(error) && !nameOverride.trim()}
              />
            </Field>

            <div className="rounded-xl border border-slate-800/80 bg-frost-bg/30 p-4">
              <div className="flex flex-wrap items-center justify-between gap-2">
                <div className="text-xs font-medium text-frost-muted">
                  Пользовательский контент
                </div>
                <span className="text-xs text-frost-muted">
                  файлов: {totalFiles} · {formatBytes(totalBytes)}
                </span>
              </div>
              {categories.length === 0 && !preview.contentSummary.optionsTxt && !preview.contentSummary.serversDat ? (
                <p className="mt-2 text-xs leading-relaxed text-frost-muted">
                  Пользовательский контент не найден — сборка будет импортирована с чистыми папками.
                </p>
              ) : (
                <div className="mt-2 flex flex-wrap gap-1.5">
                  {categories.map((category) => (
                    <Badge key={category.key} tone="neutral">
                      {category.label}: {category.files} · {formatBytes(category.bytes)}
                    </Badge>
                  ))}
                  {preview.contentSummary.optionsTxt ? (
                    <Badge tone="neutral">options.txt</Badge>
                  ) : null}
                  {preview.contentSummary.serversDat ? (
                    <Badge tone="neutral">servers.dat</Badge>
                  ) : null}
                </div>
              )}
              <div className="mt-2 flex flex-wrap gap-x-4 gap-y-1 text-xs text-frost-muted">
                <span>Файлы игры, логи и данные аккаунта не копируются.</span>
                {preview.memoryMaxMb !== null ? (
                  <span>
                    Память: <span className="text-frost-muted">{preview.memoryMaxMb} МиБ</span>
                  </span>
                ) : (
                  <span>Память: по умолчанию</span>
                )}
              </div>
            </div>

            {preview.warnings.length > 0 ? (
              <div className="rounded-xl border border-frost-warning/25 bg-frost-warning/[0.06] px-4 py-3">
                <div className="flex items-start gap-2 text-xs font-medium text-frost-warning">
                  <AlertTriangle className="mt-0.5 h-4 w-4 shrink-0" strokeWidth={1.9} aria-hidden="true" />
                  Предупреждения
                </div>
                <ul className="mt-2 list-inside list-disc space-y-1 text-xs leading-relaxed text-frost-warning/90">
                  {preview.warnings.map((warning, index) => (
                    <li key={`${index}-${warning}`}>{warning}</li>
                  ))}
                </ul>
              </div>
            ) : null}

            <p className="flex items-start gap-2 text-xs leading-relaxed text-frost-muted">
              <CheckCircle2 className="mt-0.5 h-4 w-4 shrink-0 text-frost-success" strokeWidth={1.9} aria-hidden="true" />
              <span>Загрузчик и файлы игры установятся автоматически.</span>
            </p>
          </>
        ) : null}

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
