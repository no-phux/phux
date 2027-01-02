// What one flush costs here, after 8 KB more in a file.
#include <fcntl.h>
#include <stdio.h>
#include <stdlib.h>
#include <time.h>
#include <unistd.h>
static double now(void){struct timespec t;clock_gettime(CLOCK_MONOTONIC,&t);return t.tv_sec*1e3+t.tv_nsec/1e6;}
static int by(const void*a,const void*b){double x=*(double*)a,y=*(double*)b;return x<y?-1:x>y;}
int main(void){
  const char*names[]={"fsync","barrier","full"}; static char b[8192]; double all[200];
  for(int how=0;how<3;how++){
    int f=open("flush.tmp",O_CREAT|O_RDWR|O_TRUNC,0600);
    for(int i=0;i<200;i++){ b[0]=i; if(write(f,b,sizeof b)<0)return 1; double t=now();
      int r=how==0?fsync(f):how==1?fcntl(f,F_BARRIERFSYNC):fcntl(f,F_FULLFSYNC); if(r<0)perror(names[how]);
      all[i]=now()-t; }
    close(f); qsort(all,200,sizeof*all,by);
    printf("flush | %s | middle %.2f ms | 95 of 100 %.2f ms | worst %.2f ms\n",names[how],all[100],all[190],all[199]); }
  unlink("flush.tmp"); return 0; }
