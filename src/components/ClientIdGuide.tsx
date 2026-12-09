import React from "react";
import { useI18n } from "../i18n";
import { openExternalLink } from "../links";
import type { AppSettings, CloudProvider } from "../types";

interface ClientIdGuideProps {
  draft: AppSettings;
  setDraft: React.Dispatch<React.SetStateAction<AppSettings>>;
  busy: boolean;
  saving: boolean;
  onSave: () => void;
  /** Shows only this provider's steps and fields. */
  provider?: CloudProvider;
}

/** How to create the Client ID of each provider, and the fields to paste it in. */
export const ClientIdGuide: React.FC<ClientIdGuideProps> = ({
  draft,
  setDraft,
  busy,
  saving,
  onSave,
  provider,
}) => {
  const { t } = useI18n();
  return (
    <div className="space-y-3 text-xs">
      <p className="text-[#422006] leading-relaxed">
        {t(
          "Para conectar direto à sua nuvem sem depender de servidores de terceiros, cole abaixo o ",
          "To connect directly to your cloud without relying on third-party servers, paste below the free "
        )}
        <strong>Client ID</strong>
        {t(
          " gratuito da sua conta Google ou Microsoft:",
          " from your Google or Microsoft account:"
        )}
      </p>
      <button
        type="button"
        onClick={() =>
          void openExternalLink(
            t(
              "https://github.com/jusgador/a-note/blob/main/docs/cloud-client-id.pt-BR.md",
              "https://github.com/jusgador/a-note/blob/main/docs/cloud-client-id.md"
            ),
            t
          ).catch(() => {})
        }
        className="text-[11px] font-semibold text-amber-800 hover:underline"
      >
        {t("Abrir o guia completo no navegador", "Open the full guide in your browser")}
      </button>

      <div className="grid grid-cols-1 gap-2.5">
        {(!provider || provider === "googleDrive") && (
        <div className="p-2.5 rounded-md bg-white border border-amber-200 space-y-2">
          <div className="font-bold text-[#422006]">Google Drive (Google Cloud Console)</div>
          <ol className="list-decimal list-inside text-[11px] text-[#57534e] space-y-0.5">
            <li>
              {t("Acesse ", "Go to ")}
              <code>console.cloud.google.com</code>
              {t(" → crie um projeto → ative a ", " → create a project → enable the ")}
              <strong>Google Drive API</strong>.
            </li>
            <li>
              {t("Configure a tela de permissão OAuth (tipo ", "Set up the OAuth consent screen (type ")}
              <strong>{t("Externo", "External")}</strong>
              {t(
                ", sem logotipo: com logo, publicar exige verificação do Google) e, em ",
                ", no logo: with one, publishing needs Google's verification) and, under "
              )}
              <strong>{t("Público-alvo", "Audience")}</strong>
              {t(", clique em ", ", click ")}
              <strong>{t("Publicar app", "Publish app")}</strong>.
            </li>
            <li>
              {t("Em ", "In ")}
              <strong>{t("Clientes", "Clients")}</strong>
              {t(" → Criar cliente (ou ", " → Create client (or ")}
              <strong>{t("Credenciais → ID do cliente OAuth", "Credentials → OAuth client ID")}</strong>
              {t(", em painéis antigos) → tipo ", ", on older consoles) → type ")}
              <strong>{t("App para computador (Desktop)", "Desktop app")}</strong>.
            </li>
            <li>
              {t(
                "Copie o Client ID (e o Client Secret gerado) e cole abaixo:",
                "Copy the Client ID (and generated Client Secret) and paste below:"
              )}
            </li>
          </ol>
          <p className="p-2 rounded bg-amber-100 border border-amber-300 text-[11px] text-[#422006] leading-relaxed">
            {t(
              "Enquanto o projeto do Google estiver “Em teste”, a autorização expira a cada 7 dias e a sincronização para até você reconectar (as notas continuam no dispositivo). Se você conectou antes de publicar, desconecte e conecte de novo em cada dispositivo.",
              "While the Google project is in “Testing”, the authorization expires every 7 days and sync stops until you reconnect (your notes stay on the device). If you connected before publishing, disconnect and connect again on each device."
            )}
          </p>
          <div className="grid grid-cols-1 sm:grid-cols-2 gap-2">
            <input
              type="text"
              value={draft.oauth.googleClientId}
              onChange={(e) =>
                setDraft({
                  ...draft,
                  oauth: { ...draft.oauth, googleClientId: e.target.value },
                })
              }
              placeholder="Google Client ID (...apps.googleusercontent.com)"
              className="px-2.5 py-1.5 rounded border border-[#d6cfc2] font-mono text-[11px]"
            />
            <input
              type="password"
              value={draft.oauth.googleClientSecret}
              onChange={(e) =>
                setDraft({
                  ...draft,
                  oauth: { ...draft.oauth, googleClientSecret: e.target.value },
                })
              }
              placeholder={t(
                "Google Client Secret (se fornecido)",
                "Google Client Secret (if provided)"
              )}
              className="px-2.5 py-1.5 rounded border border-[#d6cfc2] font-mono text-[11px]"
            />
          </div>
        </div>

        )}

        {(!provider || provider === "oneDrive") && (
        <div className="p-2.5 rounded-md bg-white border border-amber-200 space-y-2">
          <div className="font-bold text-[#422006]">OneDrive (Microsoft Entra / Azure)</div>
          <ol className="list-decimal list-inside text-[11px] text-[#57534e] space-y-0.5">
            <li>
              {t("Acesse ", "Go to ")}
              <code>portal.azure.com</code> →{" "}
              <strong>{t("Registros de Aplicativo", "App registrations")}</strong>
              {t(
                " → Novo registro (contas pessoais + corporativas).",
                " → New registration (personal + work accounts)."
              )}
            </li>
            <li>
              {t(
                "Deixe o URI de redirecionamento em branco. Depois de registrar, abra ",
                "Leave the redirect URI empty. After registering, open "
              )}
              <strong>{t("Manifesto", "Manifest")}</strong>
              {t(", deixe ", ", make ")}
              <code>publicClient</code>
              {t(" assim e salve:", " look like this and save:")}
              <code className="block mt-1 p-1.5 rounded bg-stone-100 break-all select-all">
                {'"publicClient": { "redirectUris": ["http://127.0.0.1/callback"] },'}
              </code>
            </li>
            <li>
              {t("Copie o ", "Copy the ")}
              <strong>Application (client) ID</strong>
              {t(" e cole abaixo:", " and paste below:")}
            </li>
          </ol>
          <input
            type="text"
            value={draft.oauth.onedriveClientId}
            onChange={(e) =>
              setDraft({
                ...draft,
                oauth: { ...draft.oauth, onedriveClientId: e.target.value },
              })
            }
            placeholder="OneDrive Application (Client) ID (UUID)"
            className="w-full px-2.5 py-1.5 rounded border border-[#d6cfc2] font-mono text-[11px]"
          />
        </div>
        )}
      </div>

      <div className="flex justify-end">
        <button
          type="button"
          disabled={busy}
          onClick={onSave}
          className="px-3 py-1.5 rounded-md bg-[#eab308] hover:bg-[#ca8a04] text-[#422006] text-xs font-bold"
        >
          {saving
            ? t("Salvando...", "Saving...")
            : provider
            ? t("Salvar Client ID", "Save Client ID")
            : t("Salvar Client IDs", "Save Client IDs")}
        </button>
      </div>
    </div>
  );
};
