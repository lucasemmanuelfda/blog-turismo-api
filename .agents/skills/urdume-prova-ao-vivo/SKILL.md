---
name: urdume-prova-ao-vivo
description: >
  Prova ao vivo depois de merge/deploy neste repo: painel de saúde ok,
  home e sitemap 200, amostra afetada conferida, CI verde. Use após
  qualquer merge ou deploy, antes de fechar card do quadro ou dizer que
  a tarefa terminou.
license: MIT
---

# Urdume — prova ao vivo

Merge feito não é tarefa feita. Card do quadro (`docs/urdume/quadro.md`)
só fecha com prova; sem prova, continua em "Fazendo".

Depois de merge/deploy, conferir e registrar o resultado:

- [ ] CI do PR todo verde (nenhum check falhando ou pendente esquecido).
- [ ] Painel de saúde ok:
  `https://blog-turismo-api.onrender.com/health/blog`
- [ ] Home respondendo 200.
- [ ] Sitemap respondendo 200.
- [ ] Amostra do que a mudança afetou, conferida de verdade (página,
  post ou rota específica — não só "o site abriu").
- [ ] Se algo falhar: reportar o erro real do painel/log, sem chutar
  causa; reverter o PR se a mudança quebrou produção.

Reportar com o que foi conferido e o resultado de cada item — prova,
não promessa.
