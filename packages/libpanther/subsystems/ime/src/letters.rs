//! 変換エンジンがキーから受け取る字母（ハングル、注音、倉頡）。配列の刻印が英字だけのとき、どのキーで何が入るかを画面が
//! 示すために使う。
//!
//! どの表も `<打つ字>=<字母>` を空白で区切って並べる。打つ字は、配列がそのキーに割り当てている字（Shift を押して打つ字は
//! その字）なので、英字の場所が違う配列でも使える。表は Windows の同梱のエンジンに 1 打ずつ渡して得た
//! （`windows::test::the_letters_match_the_engines` が確かめる）。

/// 2 ボル式。
pub(crate) const DUBEOLSIK: &str = "A=ㅁ B=ㅠ C=ㅊ D=ㅇ E=ㄸ F=ㄹ G=ㅎ H=ㅗ I=ㅑ J=ㅓ K=ㅏ L=ㅣ M=ㅡ N=ㅜ \
O=ㅒ P=ㅖ Q=ㅃ R=ㄲ S=ㄴ T=ㅆ U=ㅕ V=ㅍ W=ㅉ X=ㅌ Y=ㅛ Z=ㅋ a=ㅁ b=ㅠ c=ㅊ d=ㅇ e=ㄷ f=ㄹ g=ㅎ h=ㅗ i=ㅑ j=ㅓ k=ㅏ l=ㅣ \
m=ㅡ n=ㅜ o=ㅐ p=ㅔ q=ㅂ r=ㄱ s=ㄴ t=ㅅ u=ㅕ v=ㅍ w=ㅈ x=ㅌ y=ㅛ z=ㅋ";

/// 3 ボル式最終。
pub(crate) const SEBEOLSIK_FINAL: &str = "!=ㄲ \"=· #=ㅈ $=ㄿ %=ㄾ &=“ '=ㅌ (=' )=~ *=” -=) /=ㅗ 0=ㅋ 1=ㅎ \
2=ㅆ 3=ㅂ 4=ㅛ 5=ㅠ 6=ㅑ 7=ㅖ 8=ㅢ 9=ㅜ :=4 ;=ㅂ <=, ==> >=. ?=! @=ㄺ A=ㄷ B=? C=ㅋ D=ㄼ E=ㄵ F=ㄻ G=ㅒ H=0 I=7 J=1 K=2 \
L=3 M=\" N=- O=8 P=9 Q=ㅍ R=ㅀ S=ㄶ T=ㄽ U=6 V=ㄳ W=ㅌ X=ㅄ Y=5 Z=ㅊ [=( \\=: ]=< ^== _=; `=* a=ㅇ b=ㅜ c=ㅔ d=ㅣ e=ㅕ \
f=ㅏ g=ㅡ h=ㄴ i=ㅁ j=ㅇ k=ㄱ l=ㅈ m=ㅎ n=ㅅ o=ㅊ p=ㅍ q=ㅅ r=ㅐ s=ㄴ t=ㅓ u=ㄷ v=ㅗ w=ㄹ x=ㄱ y=ㄹ z=ㅁ {=% |=\\ }=/ ~=※";

/// 3 ボル式 390。
pub(crate) const SEBEOLSIK_390: &str = "!=ㅈ '=ㅌ /=ㅗ 0=ㅋ 1=ㅎ 2=ㅆ 3=ㅂ 4=ㅛ 5=ㅠ 6=ㅑ 7=ㅖ 8=ㅢ 9=ㅜ ;=ㅂ <=2 \
>=3 A=ㄷ B=! C=ㄻ D=ㄺ E=ㅋ F=ㄲ G=/ H=' I=8 J=4 K=5 L=6 M=1 N=0 O=9 P=> Q=ㅍ R=ㅒ S=ㄶ T=; U=7 V=ㅀ W=ㅌ X=ㅄ Y=< Z=ㅊ \
a=ㅇ b=ㅜ c=ㅔ d=ㅣ e=ㅕ f=ㅏ g=ㅡ h=ㄴ i=ㅁ j=ㅇ k=ㄱ l=ㅈ m=ㅎ n=ㅅ o=ㅊ p=ㅍ q=ㅅ r=ㅐ s=ㄴ t=ㅓ u=ㄷ v=ㅗ w=ㄹ x=ㄱ y=ㄹ z=ㅁ";

/// 3 ボル式순아래（Shift を使わない）。
pub(crate) const SEBEOLSIK_NOSHIFT: &str = "'=ㅌ -=ㅈ /=ㄷ 0=ㅒ 1=ㅎ 2=ㅆ 3=ㅂ 4=ㅛ 5=ㅠ 6=ㅑ 7=ㅖ 8=ㅢ 9=ㅋ ;=ㅂ <=2 \
==ㅊ >=3 A=ㅇ B=! C=\\ D=] E=ㅕ F=ㅏ G=/ H=' I=8 J=4 K=5 L=6 M=1 N=0 O=9 P=> Q=ㅅ R=ㅐ S=[ T=; U=7 V=ㅗ W=ㄹ X== Y=< \
Z=- [=ㅌ \\=ㅋ ]=ㅍ a=ㅇ b=ㅜ c=ㅔ d=ㅣ e=ㅕ f=ㅏ g=ㅡ h=ㄴ i=ㅁ j=ㅇ k=ㄱ l=ㅈ m=ㅎ n=ㅅ o=ㅊ p=ㅍ q=ㅅ r=ㅐ s=ㄴ t=ㅓ \
u=ㄷ v=ㅗ w=ㄹ x=ㄱ y=ㄹ z=ㅁ";

/// 2 ボル式の並びで打つ 3 ボル式。
pub(crate) const SEBEOLSIK_DUBEOL: &str = "A=ㅁ B=ㅠ C=ㅊ D=ㅇ E=ㄷ F=ㄹ G=ㅎ H=ㅗ I=ㅑ J=ㅓ K=ㅏ L=ㅣ M=ㅡ N=ㅜ O=ㅒ \
P=ㅖ Q=ㅂ R=ㄱ S=ㄴ T=ㅅ U=ㅕ V=ㅍ W=ㅈ X=ㅌ Y=ㅛ Z=ㅋ a=ㅁ b=ㅠ c=ㅊ d=ㅇ e=ㄷ f=ㄹ g=ㅎ h=ㅗ i=ㅑ j=ㅓ k=ㅏ l=ㅣ m=ㅡ n=ㅜ \
o=ㅐ p=ㅔ q=ㅂ r=ㄱ s=ㄴ t=ㅅ u=ㅕ v=ㅍ w=ㅈ x=ㅌ y=ㅛ z=ㅋ ~=※";

/// 안마태。単独では形の無い古い終声の字母（`B`、`N`、`?`）は除く。
pub(crate) const AHNMATAE: &str = "'=. ,=ㅁ .=ㄹ /=ㅎ ;=ㅜ A=ㅂ C=ㅂ D=ㄷ E=ㄴ F=ㄱ G=ㆁ H=ㅓ I=/ J=ㆍ K=ㅣ L=ㅗ M=ㄴ \
O=[ P=] Q=ㅁ R=ㄹ S=ㅈ T=ㆆ U=' V=ㄱ W=ㅿ X=ㄷ Y=; Z=ㅈ [=, ]=? a=ㅂ b=ㅇ c=ㅂ d=ㄷ e=ㄴ f=ㄱ g=ㅇ h=ㅓ i=ㅡ j=ㅏ k=ㅣ \
l=ㅗ m=ㄴ n=ㅅ o=ㅛ p=ㅠ q=ㅁ r=ㄹ s=ㅈ t=ㅎ u=ㅑ v=ㄱ w=ㅅ x=ㄷ y=ㅕ z=ㅈ";

/// 注音（大千式）。声調のキーは、音節の後に打ったときだけ入る。
pub(crate) const ZHUYIN: &str = ",=ㄝ -=ㄦ .=ㄡ /=ㄥ 0=ㄢ 1=ㄅ 2=ㄉ 3=ˇ 4=ˋ 5=ㄓ 6=ˊ 7=˙ 8=ㄚ 9=ㄞ ;=ㄤ a=ㄇ b=ㄖ c=ㄏ \
d=ㄎ e=ㄍ f=ㄑ g=ㄕ h=ㄘ i=ㄛ j=ㄨ k=ㄜ l=ㄠ m=ㄩ n=ㄙ o=ㄟ p=ㄣ q=ㄆ r=ㄐ s=ㄋ t=ㄔ u=ㄧ v=ㄒ w=ㄊ x=ㄌ y=ㄗ z=ㄈ";

/// 倉頡の字根。
pub(crate) const CANGJIE: &str = "a=日 b=月 c=金 d=木 e=水 f=火 g=土 h=竹 i=戈 j=十 k=大 l=中 m=一 n=弓 o=人 p=心 q=手 \
r=口 s=尸 t=廿 u=山 v=女 w=田 x=難 y=卜 z=符";
