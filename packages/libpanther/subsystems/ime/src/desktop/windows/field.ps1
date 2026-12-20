# 入力欄を 1 つ出し、中身が変わるたびにファイルへ書くアプリ（tests.rs が 64 ビットと 32 ビットの PowerShell で動かす）。
param([string]$Kind, [string]$Out)
Add-Type -AssemblyName System.Windows.Forms
$form = New-Object Windows.Forms.Form -Property @{ Text = 'panther-field'; Width = 500; Height = 200; TopMost = $true }
$field = if ($Kind -eq 'rich') { New-Object Windows.Forms.RichTextBox } else { New-Object Windows.Forms.TextBox }
if ($Kind -eq 'secret') { $field.UseSystemPasswordChar = $true }
$field.Dock = 'Fill'
$field.Font = New-Object Drawing.Font('Yu Gothic UI', 20)
$field.add_TextChanged({ [IO.File]::WriteAllText($Out, $field.Text) })
$form.Controls.Add($field)
$form.add_Shown({ $form.Activate(); $field.Focus() })
[Windows.Forms.Application]::Run($form)
