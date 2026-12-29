---
name: urdume-segredos
description: >
  Checklist de segredos antes de qualquer push neste repo público: nunca
  imprimir valor, só nomes de variáveis. Use antes de commit/push/PR, ao
  mexer em configuração, ou quando o usuário falar de chave, token ou
  segredo.
license: MIT
---

# Urdume — segredos (repo público)

Regra central: **valor de segredo nunca aparece** — nem em código, spec,
PR, log ou conversa. Só o **nome** da variável (ex.: `DATABASE_URL`).
As regras gerais de segurança estão no `AGENTS.md`; aqui é só o
checklist pré-push.

- [ ] Nenhum valor colado em arquivo, mensagem de commit ou corpo de PR.
- [ ] Para conferir o que existe, listar só nomes: `gh secret list`
  (nunca tentar ler o valor — ele não é legível, e é assim que deve ser).
- [ ] Proibido `cat .env` ou equivalente que ecoe valores no terminal/log.
- [ ] Ao procurar vazamento com `grep`, não ecoar o achado: contar
  ocorrências ou mascarar a saída; se achar algo, tratar como vazado
  (revogar/rotacionar), não "só apagar do arquivo".
- [ ] Spec e PR citam segredo só pelo nome da variável.
- [ ] `.gitignore` e push protection do GitHub já estão ativos, mas são
  trava parcial: pegam padrões conhecidos, não tudo. O checklist acima
  continua valendo.
- [ ] Segredo novo entra pela página segura/variável de ambiente do
  serviço — nunca digitado em chat nem commitado "temporariamente".
