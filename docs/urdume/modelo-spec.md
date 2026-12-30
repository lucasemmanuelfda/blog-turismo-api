# Modelo de spec

Copiar, preencher, apagar o que não se aplica. Spec boa cabe numa tela;
se passar de ~15 linhas na versão enxuta, provavelmente o escopo está
grande demais — quebre em duas.

## Versão enxuta (padrão — vai no corpo do PR)

```markdown
## Problema
<O que está errado/faltando, com evidência: log, número, link, print.
Sem evidência, é palpite — diga que é palpite.>

## Escopo
- <o que esta mudança faz, item a item>

## Fora de escopo
- <o que ela NÃO faz — obrigatório, mesmo que seja "nada além do acima">

## Critérios de aceite (verificáveis)
- [ ] <condição que dá para conferir com um comando, teste ou tela>

## Prova ao vivo
<o que será conferido depois do merge/deploy: painel de saúde, home,
sitemap, amostra afetada — com o resultado esperado>

## Risco / reversão
<O que pode quebrar e como desfazer (ex.: revert do PR)>

## Segredos
<Só NOMES de variáveis envolvidas, nunca valores. Se nenhum: "nenhum".>
```

## Variante longa (tarefa grande → arquivo em `docs/urdume/specs/`)

Usar quando a tarefa é grande, envolve decisão do dono ou segurança.
Além de tudo da versão enxuta:

```markdown
## Frentes de trabalho
<Dividir em pelo menos 5 frentes paralelas independentes, cada uma com
um responsável (subagente) e um coordenador que junta o resultado.>

| Frente | Responsável | Critério de aceite da frente |
|---|---|---|
| 1. ... | ... | ... |
| 2. ... | ... | ... |
| 3. ... | ... | ... |
| 4. ... | ... | ... |
| 5. ... | ... | ... |

## Decisões do dono
<O que só o dono decide; o resto segue autônomo.>

## Ordem e dependências
<O que precisa vir antes do quê; o que pode rodar em paralelo.>
```

Regra prática: cada frente precisa ter critério próprio e verificável —
"frente concluída" sem prova não conta.
