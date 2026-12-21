import { useEffect, useState } from "react";
import { Bookmark } from "lucide-react";

import { Button } from "../../components/ui/Button";
import { Switch } from "../../components/ui/Form";
import { Modal } from "../../components/ui/Modal";
import { api, toAppError } from "../../lib/ipc";
import type { HabitsSnapshot } from "../../lib/types";

export interface CaptureHabitsModalProps {
  open: boolean;
  instanceId: string;
  instanceName: string;
  onClose: () => void;
  onSaved: (snapshot: HabitsSnapshot) => void;
}

export function CaptureHabitsModal({
  open,
  instanceId,
  instanceName,
  onClose,
  onSaved,
}: CaptureHabitsModalProps) {
  const [optionsTxt, setOptionsTxt] = useState(true);
  const [serversDat, setServersDat] = useState(true);
  const [resourcepacks, setResourcepacks] = useState(true);
  const [submitting, setSubmitting] = useState(false);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    if (!open) return;
    setOptionsTxt(true);
    setServersDat(true);
    setResourcepacks(true);
    setSubmitting(false);
    setError(null);
  }, [open]);

  const handleClose = () => {
    if (!submitting) onClose();
  };

  const handleSave = async () => {
    if (submitting) return;
    if (!optionsTxt && !serversDat && !resourcepacks) {
      setError("Выберите хотя бы один элемент для сохранения.");
      return;
    }
    setSubmitting(true);
    setError(null);
    try {
      const snapshot = await api.captureHabits(instanceId, {
        optionsTxt,
        serversDat,
        resourcepacks,
      });
      onSaved(snapshot);
    } catch (reason) {
      const appError = toAppError(reason);
      setError(
        appError.details ? `${appError.message} (${appError.details})` : appError.message,
      );
    } finally {
      setSubmitting(false);
    }
  };

  return (
    <Modal
      open={open}
      onClose={handleClose}
      title="Сохранить в «Мои привычки»"
      description={`Настройки из сборки «${instanceName}» заменят предыдущие сохранённые.`}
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
            icon={Bookmark}
            loading={submitting}
            onClick={() => void handleSave()}
          >
            Сохранить
          </Button>
        </>
      }
    >
      <div className="space-y-2">
        <Switch
          checked={optionsTxt}
          onChange={(value) => {
            setOptionsTxt(value);
            if (error) setError(null);
          }}
          label="Настройки игры"
          description="Графика, управление и язык."
          disabled={submitting}
        />
        <Switch
          checked={serversDat}
          onChange={(value) => {
            setServersDat(value);
            if (error) setError(null);
          }}
          label="Список серверов"
          description="Сохранённые серверы в игре."
          disabled={submitting}
        />
        <Switch
          checked={resourcepacks}
          onChange={(value) => {
            setResourcepacks(value);
            if (error) setError(null);
          }}
          label="Ресурспаки"
          description="Файлы и папки ресурспаков."
          disabled={submitting}
        />

        <p className="pt-1 text-xs leading-relaxed text-frost-muted">
          Чего нет в сборке — пропускается. Автоприменение настраивается в «Общих настройках».
        </p>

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
