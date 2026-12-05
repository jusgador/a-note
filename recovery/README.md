# Recovery tools / Ferramentas de recuperação

Open an A Note vault without the app. Step-by-step guide: [docs/recovery.md](../docs/recovery.md).
Abrir um cofre do A Note sem o aplicativo. Guia passo a passo: [docs/recovery.pt-BR.md](../docs/recovery.pt-BR.md).

* `anote-recovery.html`: one self-contained page that decrypts a vault offline in any browser.
  Built from `web/` with `pnpm build:recovery`. / página única que decifra o cofre offline em
  qualquer navegador.
* `anote_recovery.py`: decrypts a vault folder, `vault.snote` or `.sbackup` into plain files
  (`pip install pynacl`). / decifra pasta do cofre, `vault.snote` ou `.sbackup` em arquivos comuns.
* `sample/`: a sample vault with fake data; `credentials.json` has what opens it. Rebuild it with
  `cargo test write_recovery_sample -- --ignored` (in `src-tauri`). / cofre de exemplo com dados
  fictícios; `credentials.json` tem o que o abre.
