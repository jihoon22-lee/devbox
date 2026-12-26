-- Both scale tests start from an empty migrated fixture. Tied dates exercise both cursor keys.
WITH RECURSIVE numbers(n) AS (VALUES(1) UNION ALL SELECT n+1 FROM numbers WHERE n<1000),
tasks AS (SELECT n, printf('a%032d',n) AS id, 1700000000000+n/7 AS at FROM numbers)
INSERT INTO agents_tasks(id,state,updated_ms,closed_ms,body)
SELECT id,'closed',at,at,json_object(
  'id',id,'title','시험 대화 '||n,'profile','chat','mode','chat','state','closed',
  'location','directory','workdir','/owned','port',20000,'prompt','확인해 주세요',
  'followUps',json_array(),'closedHow','ended','createdMs',at-1000,'updatedMs',at,'closedMs',at)
FROM tasks;

INSERT INTO agents_chats(id,generation,applied_seq,change,body)
SELECT id,1,30,30,'{"tool":"synthetic","process":"off","head":30}' FROM agents_tasks;

WITH RECURSIVE positions(p) AS (VALUES(1) UNION ALL SELECT p+1 FROM positions WHERE p<30)
INSERT INTO agents_items(chat,position,key,change,kind,open,body)
SELECT id,p,'row-'||p,p,CASE p%2 WHEN 1 THEN 'user' ELSE 'answer' END,0,
  json_object('turn','turn-'||((p+1)/2),'generation',1,'item',json(
    CASE p%2 WHEN 1 THEN json_object('kind','user','text','확인해 주세요 '||p)
    ELSE json_object('kind','answer','questions',json_array(),'text',
      '작업 기록 '||p||
      CASE WHEN p=30 AND id=printf('a%032d',73) THEN ' 물총새' ELSE '' END||
      CASE WHEN p=20 AND CAST(substr(id,2) AS INTEGER)%3=0 THEN ' 바다 위의 달빛' ELSE '' END||
      CASE WHEN p=10 AND CAST(substr(id,2) AS INTEGER)%5=0 THEN ' background worker' ELSE '' END)
    END))
FROM agents_chats CROSS JOIN positions;
