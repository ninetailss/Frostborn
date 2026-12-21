import { useEffect, useState, type FormEvent } from "react";
import { UserPlus } from "lucide-react";

import { Button } from "../../components/ui/Button";
import { Field, Input } from "../../components/ui/Form";
import { Modal } from "../../components/ui/Modal";
import { api, toAppError } from "../../lib/ipc";
import type { AccountsView } from "../../lib/types";

const NICK_PATTERN = /^[A-Za-z0-9_]+$/;

function validateNick(nick: string): string | null {
  const length = nick.length;
  if (length < 3 || length > 16) {
    return "Никнейм должен содержать от 3 до 16 символов.";
  }
  if (!NICK_PATTERN.test(nick)) {
    return "Используйте только латиницу, цифры и подчёркивание.";
  }
  return null;
}

export interface AddOfflineModalProps {
  open: boolean;
  onClose: () => void;
  onAdded: (view: AccountsView) => void;
}

export function AddOfflineModal({ open, onClose, onAdded }: AddOfflineModalProps) {
  const [nick, setNick] = useState("");
  const [error, setError] = useState<string | null>(null);
  const [submitting, setSubmitting] = useState(false);

  useEffect(() => {
    if (open) {
      setNick("");
      setError(null);
      setSubmitting(false);
    }
  }, [open]);

  const trimmed = nick.trim();
  const nickError = validateNick(trimmed);

  const handleClose = () => {
    if (!submitting) onClose();
  };

  const handleSubmit = async (event: FormEvent<HTMLFormElement>) => {
    event.preventDefault();
    if (submitting) return;
    const validation = validateNick(trimmed);
    if (validation) {
      setError(validation);
      return;
    }
    setSubmitting(true);
    setError(null);
    try {
      const view = await api.addOfflineAccount(trimmed);
      onAdded(view);
    } catch (reason) {
      const appError = toAppError(reason);
      setError(appError.message);
    } finally {
      setSubmitting(false);
    }
  };

  return (
    <Modal
      open={open}
      onClose={handleClose}
      title="Оффлайн-аккаунт"
      size="sm"
      closeOnOverlay={!submitting}
      hideCloseButton={submitting}
      footer={
        <>
          <Button variant="secondary" onClick={handleClose} disabled={submitting}>
            Отмена
          </Button>
          <Button
            variant="primary"
            type="submit"
            form="add-offline-account-form"
            icon={UserPlus}
            loading={submitting}
          >
            Добавить аккаунт
          </Button>
        </>
      }
    >
      <form id="add-offline-account-form" onSubmit={handleSubmit} className="space-y-4" noValidate>
        <Field
          label="Никнейм"
          htmlFor="offline-account-nick"
          hint="3–16 символов: латиница, цифры и _"
          error={trimmed.length > 0 ? nickError : null}
        >
          <Input
            id="offline-account-nick"
            name="offline-nick"
            value={nick}
            onChange={(event) => {
              setNick(event.target.value);
              if (error) setError(null);
            }}
            placeholder="Например, Steve"
            maxLength={16}
            autoFocus
            autoComplete="off"
            autoCapitalize="off"
            spellCheck={false}
            disabled={submitting}
            invalid={Boolean(error) || (trimmed.length > 0 && Boolean(nickError))}
          />
        </Field>

        {error ? (
          <div
            role="alert"
            className="rounded-xl border border-frost-danger/25 bg-frost-danger/[0.06] px-4 py-3 text-sm leading-relaxed text-frost-danger"
          >
            {error}
          </div>
        ) : null}
      </form>
    </Modal>
  );
}
