# 入力欄を 1 つ出し、中身が変わるたびにファイルへ書くアプリ（tests.rs が 64 ビットと 32 ビットの PowerShell で動かす）。
param([string]$Kind, [string]$Out)
Add-Type -AssemblyName System.Windows.Forms
$form = New-Object Windows.Forms.Form -Property @{ Text = 'panther-field'; Width = 500; Height = 200; TopMost = $true }
$field = if ($Kind -eq 'rich') { New-Object Windows.Forms.RichTextBox } else { New-Object Windows.Forms.TextBox }
if ($Kind -eq 'secret') { $field.UseSystemPasswordChar = $true }
$scope = @{ scoped = 31; private = 61 }[$Kind]
if ($scope) {
    # 入力欄の種類を名乗り、IME は止めない欄（Web のブラウザーのパスワードの欄と、プライベートブラウズの欄と同じ）。31 は IS_PASSWORD、
    # 61 は IS_PRIVATE。
    $native = Add-Type -PassThru -Name Scope -MemberDefinition '[DllImport("msctf.dll")] public static extern int SetInputScope(IntPtr window, int scope);'
    $field.add_HandleCreated({ [void]$native::SetInputScope($field.Handle, $scope) })
}
$field.Dock = 'Fill'
$field.Font = New-Object Drawing.Font('Yu Gothic UI', 20)
$field.add_TextChanged({ [IO.File]::WriteAllText($Out, $field.Text) })
$form.Controls.Add($field)
$form.add_Shown({ $form.Activate(); $field.Focus() })
[Windows.Forms.Application]::Run($form)
