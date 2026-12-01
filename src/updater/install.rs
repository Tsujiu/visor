//! Gerenciador de inicialização do instalador e instruções para atualização portátil.

use std::path::Path;
use std::process::Command;

use crate::system::explorer::reveal_in_explorer;
use crate::updater::download::updates_dir;

fn is_installed_exe_path(exe_path: &Path, local_appdata_root: Option<&Path>) -> bool {
    if let Some(parent) = exe_path.parent()
        && parent.join("unins000.exe").is_file()
    {
        return true;
    }
    let Some(root) = local_appdata_root else {
        return false;
    };
    let expected_install_dir = root.join("Programs").join("Visor");
    if let (Ok(canon_current), Ok(canon_dir)) =
        (exe_path.canonicalize(), expected_install_dir.canonicalize())
    {
        return canon_current.starts_with(canon_dir);
    }
    let cur_str = exe_path.as_os_str().to_string_lossy().to_ascii_lowercase();
    let exp_str = expected_install_dir
        .as_os_str()
        .to_string_lossy()
        .to_ascii_lowercase();
    cur_str.starts_with(&exp_str)
}

/// Determina se a instância atual do VISOR está rodando como instalação convencional (Inno Setup)
/// ou como versão portátil autônoma (executada de pasta avulsa ou pen drive).
pub fn is_running_installed_version() -> bool {
    let Ok(current) = std::env::current_exe() else {
        return false;
    };
    let local_appdata_root = std::env::var_os("LOCALAPPDATA").map(std::path::PathBuf::from);
    is_installed_exe_path(&current, local_appdata_root.as_deref())
}

/// Inicia o instalador oficial baixado (`Visor-Setup-*.exe`) com validações rigorosas de segurança.
///
/// O instalador convencional é executado como processo independente.
/// O VISOR atual deve ser fechado logo em seguida para que o instalador
/// possa realizar a atualização in-place sem conflitos de arquivo aberto.
pub fn launch_official_installer(installer_path: &Path) -> Result<(), String> {
    if !installer_path.exists() {
        return Err(format!(
            "O arquivo do instalador não foi encontrado em: {}",
            installer_path.display()
        ));
    }

    // 1. Validação estrita do padrão de nome do executável
    let file_name = installer_path
        .file_name()
        .and_then(|f| f.to_str())
        .unwrap_or("");
    let lower_name = file_name.to_ascii_lowercase();
    if !lower_name.starts_with("visor-setup-") || !lower_name.ends_with(".exe") {
        return Err(
            "Execução bloqueada: o arquivo não é um instalador oficial do VISOR.".to_string(),
        );
    }

    // 2. Validação do diretório seguro (deve residir dentro de %LOCALAPPDATA%\Visor\updates)
    let safe_dir = updates_dir();
    if let (Ok(canon_path), Ok(canon_dir)) =
        (installer_path.canonicalize(), safe_dir.canonicalize())
        && !canon_path.starts_with(&canon_dir) {
            return Err("Execução bloqueada: tentativa de executar instalador fora do diretório seguro de atualizações.".to_string());
        }

    Command::new(installer_path)
        .spawn()
        .map_err(|e| format!("Não foi possível iniciar o instalador: {e}"))?;

    Ok(())
}

/// Revela o pacote ZIP portátil baixado no Windows Explorer para extração pelo usuário.
pub fn reveal_portable_package(zip_path: &Path) -> Result<(), String> {
    if !zip_path.exists() {
        return Err(format!(
            "O arquivo do pacote portátil não foi encontrado em: {}",
            zip_path.display()
        ));
    }

    let _ = reveal_in_explorer(zip_path);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn test_installer_path_validation() {
        let bad_path = PathBuf::from("C:\\caminho_inexistente_12345\\setup.exe");
        let res = launch_official_installer(&bad_path);
        assert!(res.is_err());
    }

    #[test]
    fn test_arbitrary_binary_rejected() {
        // Arquivo que não seja Visor-Setup-*.exe deve ser rejeitado
        let cmd_path = PathBuf::from("C:\\Windows\\System32\\cmd.exe");
        let res = launch_official_installer(&cmd_path);
        assert!(res.is_err());
    }

    #[test]
    fn test_is_installed_exe_path_matches_inno_setup_and_rejects_portable() {
        let local_root = PathBuf::from(r"C:\Users\demo\AppData\Local");
        let installed_exe = PathBuf::from(r"C:\Users\demo\AppData\Local\Programs\Visor\visor.exe");
        let portable_exe = PathBuf::from(r"D:\PortableApps\Visor\visor.exe");

        assert!(is_installed_exe_path(&installed_exe, Some(&local_root)));
        assert!(!is_installed_exe_path(&portable_exe, Some(&local_root)));
    }
}
