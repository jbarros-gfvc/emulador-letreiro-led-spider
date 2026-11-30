# Emulador de letreiro Spider

Emulador de painel Spider em Rust. Recebe quadros de um controlador externo pela serial ou TCP/IP e os exibe em um letreiro virtual. O primeiro recorte implementa `QuickMessage` e `OutQuickMessage`.

## Clonar

```bash
git clone <URL_DO_REPOSITORIO>
cd emulador-letreiro-spider
```

Instale o Rust pelo [rustup](https://rustup.rs/) caso ainda não esteja disponível.

## Executar

```bash
cargo run
```

Cliente Python para painel real/emulador: [python/README.md](python/README.md). Detalhes do protocolo: [`docs/arquitetura-e-plano.md`](docs/arquitetura-e-plano.md).
