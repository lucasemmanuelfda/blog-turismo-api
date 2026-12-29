# SDD neste repo (adaptação do método Urdume)

Especificação antes do código: antes de mudar qualquer coisa, escrever em
poucas linhas o problema, o escopo e como saber que funcionou. Depois
implementar o mínimo (Modo Ponytail, no `AGENTS.md`) e provar ao vivo.

> **Referência honesta:** isto é uma adaptação nossa, escrita à mão, do
> método Urdume (Vibe Coding Sensato). Em 29/12/2026 o pacote oficial
> ainda não estava público/auditável (repositório e zip retornavam 404,
> sem checksum nem licença acessível), então nada foi baixado, copiado ou
> executado dele. Quando o pacote sair com licença e checksum, reavaliar
> arquivo a arquivo antes de qualquer uso.

## Precedência

1. Regras do dono do projeto e o `AGENTS.md` vencem sempre.
2. Esta pasta organiza o trabalho; ela não cria regra nova nem revoga
   nenhuma existente. Em conflito, vale o `AGENTS.md`.

## Três regras anti-burocracia

1. **A spec da melhoria diária mora no corpo do PR** (template em
   `.github/pull_request_template.md`). Não criar arquivo para isso.
2. **Spec em arquivo (`docs/urdume/specs/`) só para tarefa grande**, que
   envolva decisão do dono ou segurança.
3. **Spec não cria aprovação nova.** Mudança pequena, reversível e com CI
   verde continua mergeando de forma autônoma, como já era.

## Público × privado

Este repo é público. Aqui só entra conteúdo técnico neutro: problema,
escopo, critérios, prova. Metas internas, estratégia, valores e segredos
**nunca** entram — de segredo, só o **nome** da variável (ex.:
`DATABASE_URL`), jamais o valor. Planejamento privado fica fora do repo.

## Quando a spec é dispensável

Correção trivial e óbvia (typo, link quebrado, ajuste de texto) não
precisa de spec: título claro no PR e CI verde bastam. Se precisou
pensar "será que quebra algo?", já não é trivial — escreva a spec.

## O fluxo

1. Pegar um card do [quadro](quadro.md) (ou criar um).
2. Escrever a spec pelo [modelo](modelo-spec.md) — no corpo do PR, ou em
   `specs/` se for tarefa grande.
3. Implementar o mínimo que atende aos critérios (Ponytail).
4. CI verde → merge (pequeno/reversível: autônomo).
5. Prova ao vivo: painel de saúde ok, home e sitemap 200, amostra do que
   mudou. Sem prova, o card não fecha.
6. Mover o card para "Feito" no quadro.
