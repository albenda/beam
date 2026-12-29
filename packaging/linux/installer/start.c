// The file a person double-clicks. A desktop runs a program, but opens a script as text, so
// this small program only starts the window next to it.
#include <libgen.h>
#include <limits.h>
#include <stdio.h>
#include <stdlib.h>
#include <unistd.h>

int main(void) {
  char self[PATH_MAX], script[PATH_MAX + 32];
  ssize_t n = readlink("/proc/self/exe", self, sizeof self - 1);
  if (n < 0) return 1;
  self[n] = 0;
  snprintf(script, sizeof script, "%s/.files/installer.py", dirname(self));
  execl("/usr/bin/python3", "python3", script, (char *)NULL);
  perror("python3");
  return 1;
}
