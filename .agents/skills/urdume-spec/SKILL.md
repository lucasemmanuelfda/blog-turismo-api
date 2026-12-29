---
name: urdume-spec
description: >
  Escrever a spec antes do código neste repo (SDD, adaptação do método
  Urdume): problema com evidência, escopo, fora de escopo, critérios de
  aceite verificáveis e prova ao vivo. Use antes de qualquer mudança não
  trivial, ao abrir PR, ou quando o usuário disser "spec", "urdume" ou
  "especificação".
license: MIT
---

# Urdume — spec antes do código

Checklist curto. O fluxo completo está em `docs/urdume/README.md` e o
template em `docs/urdume/modelo-spec.md`; as regras do repo estão no
`AGENTS.md` (ele vence em qualquer conflito — não duplicar regras aqui).

- [ ] Problema escrito **com evidência** (log, número, link). Sem
  evidência, declarar que é palpite.
- [ ] Escopo em itens curtos; **fora de escopo obrigatório**, mesmo que
  seja "nada além do acima".
- [ ] Critérios de aceite verificáveis: cada um conferível com comando,
  teste ou tela. Critério vago ("melhorar X") não conta.
- [ ] Prova ao vivo definida antes de começar (o que conferir depois do
  merge/deploy e qual resultado esperado).
- [ ] Risco e reversão em uma linha. Segredos: só nomes de variáveis.
- [ ] Spec da melhoria diária vai **no corpo do PR** (template em
  `.github/pull_request_template.md`); arquivo em `docs/urdume/specs/`
  só para tarefa grande, decisão do dono ou segurança.
- [ ] Passou de ~15 linhas na versão enxuta? Escopo grande demais:
  quebrar em duas specs/PRs.
- [ ] Correção trivial e óbvia dispensa spec (título claro + CI verde).
- [ ] Spec não cria aprovação nova: pequeno + reversível + CI verde
  continua mergeando autônomo.
