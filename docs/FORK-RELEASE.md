# Smooth güncellemeleri

Bu dağıtımın kaynak dalı [custom/all-features](https://github.com/ardakrt/smooth/tree/custom/all-features). Kurulu kopyalar yalnızca [ardakrt/smooth](https://github.com/ardakrt/smooth/releases) deposundaki en son kararlı sürüme bakar. Tek başına bir commit göndermek güncelleme yayımlamaz.

## Yeni sürüm yayımlama

1. Özel dalda [Cargo.toml](../Cargo.toml) içindeki çalışma alanı sürümünü artır. Daha önce yayımlanmamış ve bir öncekinden büyük bir `X.Y.Z` seç. `cargo check --workspace` ile kilit dosyasını güncelle.
2. [CHANGELOG.md](../CHANGELOG.md) başına `## X.Y.Z` başlığıyla kullanıcıların göreceği sürüm notlarını ekle. `###` alt başlıkları ve kısa maddeler uygulama içinde de gösterilir.
3. Windows x64 üzerinde aşağıdaki kontrolleri çalıştır. Değişiklikleri gözden geçirip kaydet ve özel dala gönder.

```powershell
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
cargo build --release --locked -p smooth-shell
```

4. `origin` adresinin `ardakrt/smooth` olduğunu ve test ettiğin commit üzerinde bulunduğunu doğrula. Aşağıdaki komutta `X.Y.Z` yerine yeni sürümü yaz. Bu işlem [yayın iş akışını](../.github/workflows/release.yml) başlatır. Upstream aynı etiketi kullansa bile bu komut doğrudan yerel commit'i gönderir.

```powershell
git push origin HEAD:refs/tags/vX.Y.Z
```

5. [Actions](https://github.com/ardakrt/smooth/actions/workflows/release.yml) sayfasında iki işin de geçtiğini doğrula. Sürümde `smooth.exe` ve `SHA256SUMS.txt` olmalı. Önceki sürümde **Ayarlar → Hakkında → Güncellemeleri denetle** ile yeni sürümü kontrol et.

## Kullanıcının gördüğü akış

**Yenilikleri gör** sürüm notlarını açar. **Şimdi güncelle** dosyayı indirip boyutunu ve GitHub'ın sağladığı SHA-256 değerini denetler. Yeni programın bildirdiği sürüm etiketle uyuşursa dosya değiştirilir. Yeni sürüm başlatılamazsa Smooth önceki sürümü geri yüklemeyi dener.

Eski resmî derlemeler farklı bir depoyu denetler. Bu kanala geçiş için [bu depodaki ilk paketi](https://github.com/ardakrt/smooth/releases/latest) bir kez elle kurmak gerekir.
